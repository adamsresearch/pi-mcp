from __future__ import annotations

import argparse
import atexit
import base64
import json
import os
import socket
import threading
import uuid
from dataclasses import asdict, dataclass, is_dataclass
from pathlib import Path
from typing import Any, Callable, Literal, Mapping

from .bootloader import bootload
from .client import RemotePiClient, RemotePiError, UartStream

BinaryEncoding = Literal["utf-8", "hex", "base64"]
PowerAction = Literal["on", "off", "cycle"]


class McpConfigurationError(RuntimeError):
    pass


@dataclass(slots=True)
class ServerConfig:
    base_url: str
    api_key: str

    @classmethod
    def from_env(cls, env: Mapping[str, str] | None = None) -> ServerConfig:
        source = env or os.environ
        base_url = source.get("REMOTE_PI_SERVER", "").strip()
        api_key = source.get("REMOTE_PI_KEY", "").strip()

        missing = [
            name
            for name, value in (
                ("REMOTE_PI_SERVER", base_url),
                ("REMOTE_PI_KEY", api_key),
            )
            if not value
        ]
        if missing:
            joined = ", ".join(missing)
            raise McpConfigurationError(
                f"Missing required environment variable(s): {joined}. "
                "Set them before starting remote-pi-mcp."
            )

        return cls(base_url=base_url.rstrip("/"), api_key=api_key)


@dataclass(slots=True)
class _ManagedSession:
    session_id: str
    device_id: int
    stream: UartStream
    reserved_by_server: bool


def _mask_secret(secret: str) -> str:
    if len(secret) <= 8:
        return "*" * len(secret)
    return f"{secret[:4]}...{secret[-4:]}"


def _serialize(value: Any) -> Any:
    if is_dataclass(value):
        return asdict(value)
    if isinstance(value, Path):
        return str(value)
    if isinstance(value, list):
        return [_serialize(item) for item in value]
    if isinstance(value, dict):
        return {key: _serialize(item) for key, item in value.items()}
    return value


def _encode_payload(data: bytes, encoding: BinaryEncoding) -> str:
    if encoding == "utf-8":
        return data.decode("utf-8", errors="replace")
    if encoding == "hex":
        return data.hex()
    if encoding == "base64":
        return base64.b64encode(data).decode("ascii")
    raise ValueError(f"unsupported encoding: {encoding}")


def _decode_payload(payload: str, encoding: BinaryEncoding) -> bytes:
    if encoding == "utf-8":
        return payload.encode("utf-8")
    if encoding == "hex":
        return bytes.fromhex(payload)
    if encoding == "base64":
        return base64.b64decode(payload, validate=True)
    raise ValueError(f"unsupported encoding: {encoding}")


def _is_timeout_error(exc: BaseException) -> bool:
    return isinstance(exc, (TimeoutError, socket.timeout)) or exc.__class__.__name__ in {
        "WebSocketTimeoutException",
    }


def _set_stream_timeout(stream: UartStream, timeout_seconds: float) -> tuple[bool, float | None]:
    ws = getattr(stream, "_ws", None)
    if ws is None or not hasattr(ws, "settimeout"):
        return False, None

    previous_timeout: float | None = None
    if hasattr(ws, "gettimeout"):
        try:
            previous_timeout = ws.gettimeout()
        except Exception:
            previous_timeout = None

    ws.settimeout(timeout_seconds)
    return True, previous_timeout


def _restore_stream_timeout(stream: UartStream, previous_timeout: float | None) -> None:
    ws = getattr(stream, "_ws", None)
    if ws is None or not hasattr(ws, "settimeout"):
        return
    ws.settimeout(previous_timeout)


def _read_serial_data(stream: UartStream, timeout_seconds: float, max_bytes: int) -> bytes:
    if max_bytes <= 0:
        return b""

    changed_timeout, previous_timeout = _set_stream_timeout(stream, timeout_seconds)
    chunks: list[bytes] = []
    total = 0

    try:
        while total < max_bytes:
            try:
                chunk = stream.read()
            except Exception as exc:
                if _is_timeout_error(exc):
                    break
                raise

            if not chunk:
                break

            remaining = max_bytes - total
            chunk = chunk[:remaining]
            chunks.append(chunk)
            total += len(chunk)
    finally:
        if changed_timeout:
            _restore_stream_timeout(stream, previous_timeout)

    return b"".join(chunks)


class RemotePiMcpService:
    def __init__(self, client_factory: Callable[[], RemotePiClient], config: ServerConfig) -> None:
        self._client_factory = client_factory
        self._config = config
        self._lock = threading.RLock()
        self._sessions: dict[str, _ManagedSession] = {}

    @classmethod
    def from_env(cls, env: Mapping[str, str] | None = None) -> RemotePiMcpService:
        config = ServerConfig.from_env(env)
        return cls(
            client_factory=lambda: RemotePiClient(config.base_url, config.api_key),
            config=config,
        )

    def status(self) -> dict[str, Any]:
        with self._lock:
            open_sessions = len(self._sessions)

        return {
            "base_url": self._config.base_url,
            "api_key_preview": _mask_secret(self._config.api_key),
            "open_serial_sessions": open_sessions,
        }

    def list_devices(
        self,
        tags: dict[str, str] | None = None,
        state: str | None = None,
    ) -> list[dict[str, Any]]:
        devices = self._client_factory().list_devices(tags=tags)
        if state is not None:
            devices = [device for device in devices if device.state == state]
        return _serialize(devices)

    def list_reservations(self) -> list[dict[str, Any]]:
        return _serialize(self._client_factory().reservations())

    def reserve_device(
        self,
        device_id: int | None = None,
        tags: dict[str, str] | None = None,
    ) -> dict[str, Any]:
        reservation = self._client_factory().reserve(device_id=device_id, tags=tags)
        return _serialize(reservation)

    def release_device(self, device_id: int) -> dict[str, Any]:
        self._client_factory().release(device_id)
        return {"released": True, "device_id": device_id}

    def power_device(self, device_id: int, action: PowerAction) -> dict[str, Any]:
        self._client_factory().power(device_id, action)
        return {"device_id": device_id, "action": action, "accepted": True}

    def open_serial_session(
        self,
        device_id: int,
        reserve: bool = False,
        baud_rate: int | None = None,
    ) -> dict[str, Any]:
        client = self._client_factory()
        reserved_by_server = False
        stream: UartStream | None = None

        try:
            if reserve:
                client.reserve(device_id=device_id)
                reserved_by_server = True

            stream = client.connect(device_id)
            if baud_rate is not None:
                stream.send_control({"type": "set_uart", "baud_rate": baud_rate})
        except Exception:
            if stream is not None:
                try:
                    stream.close()
                except Exception:
                    pass
            if reserved_by_server:
                try:
                    client.release(device_id)
                except Exception:
                    pass
            raise

        session = _ManagedSession(
            session_id=f"uart-{uuid.uuid4().hex}",
            device_id=device_id,
            stream=stream,
            reserved_by_server=reserved_by_server,
        )
        with self._lock:
            self._sessions[session.session_id] = session

        return {
            "session_id": session.session_id,
            "device_id": device_id,
            "reserved_by_server": reserved_by_server,
            "baud_rate": baud_rate,
        }

    def write_serial_session(
        self,
        session_id: str,
        data: str,
        encoding: BinaryEncoding = "utf-8",
        append_newline: bool = False,
    ) -> dict[str, Any]:
        session = self._get_session(session_id)
        payload = _decode_payload(data, encoding)
        if append_newline:
            payload += b"\n"
        session.stream.write(payload)

        return {
            "session_id": session_id,
            "device_id": session.device_id,
            "bytes_written": len(payload),
        }

    def read_serial_session(
        self,
        session_id: str,
        timeout_seconds: float = 1.0,
        max_bytes: int = 4096,
        encoding: BinaryEncoding = "utf-8",
    ) -> dict[str, Any]:
        session = self._get_session(session_id)
        payload = _read_serial_data(session.stream, timeout_seconds=timeout_seconds, max_bytes=max_bytes)
        return {
            "session_id": session_id,
            "device_id": session.device_id,
            "bytes_read": len(payload),
            "encoding": encoding,
            "data": _encode_payload(payload, encoding),
        }

    def close_serial_session(self, session_id: str, release: bool = False) -> dict[str, Any]:
        with self._lock:
            session = self._sessions.pop(session_id, None)

        if session is None:
            raise RemotePiError(f"unknown serial session: {session_id}")

        released = False
        try:
            session.stream.close()
        finally:
            if release or session.reserved_by_server:
                self._client_factory().release(session.device_id)
                released = True

        return {
            "session_id": session_id,
            "device_id": session.device_id,
            "closed": True,
            "released_reservation": released,
        }

    def run_serial_command(
        self,
        device_id: int,
        command: str,
        reserve: bool = False,
        release: bool = False,
        append_newline: bool = True,
        timeout_seconds: float = 1.0,
        max_bytes: int = 4096,
        input_encoding: BinaryEncoding = "utf-8",
        output_encoding: BinaryEncoding = "utf-8",
        baud_rate: int | None = None,
    ) -> dict[str, Any]:
        client = self._client_factory()
        reserved_by_server = False
        stream: UartStream | None = None

        try:
            if reserve:
                client.reserve(device_id=device_id)
                reserved_by_server = True

            stream = client.connect(device_id)
            if baud_rate is not None:
                stream.send_control({"type": "set_uart", "baud_rate": baud_rate})

            payload = _decode_payload(command, input_encoding)
            if append_newline:
                payload += b"\n"
            stream.write(payload)

            response = _read_serial_data(stream, timeout_seconds=timeout_seconds, max_bytes=max_bytes)
            return {
                "device_id": device_id,
                "bytes_written": len(payload),
                "bytes_read": len(response),
                "output_encoding": output_encoding,
                "output": _encode_payload(response, output_encoding),
            }
        finally:
            try:
                if stream is not None:
                    stream.close()
            finally:
                if release or reserved_by_server:
                    client.release(device_id)

    def bootload_binary(
        self,
        device_id: int,
        binary_path: str,
        reserve: bool = False,
        release: bool = False,
        timeout_seconds: float = 10.0,
        capture_output_seconds: float = 1.0,
        max_output_bytes: int = 4096,
        output_encoding: BinaryEncoding = "utf-8",
    ) -> dict[str, Any]:
        client = self._client_factory()
        reserved_by_server = False
        stream: UartStream | None = None
        path = Path(binary_path).expanduser().resolve()
        image = path.read_bytes()
        boot_messages: list[str] = []

        try:
            if reserve:
                client.reserve(device_id=device_id)
                reserved_by_server = True

            stream = client.connect(device_id)
            stream = bootload(
                stream,
                image,
                timeout=timeout_seconds,
                on_print=lambda msg: boot_messages.append(msg.decode("utf-8", errors="replace")),
            )

            output = b""
            if capture_output_seconds > 0:
                output = _read_serial_data(
                    stream,
                    timeout_seconds=capture_output_seconds,
                    max_bytes=max_output_bytes,
                )

            return {
                "device_id": device_id,
                "binary_path": str(path),
                "bytes_uploaded": len(image),
                "boot_messages": boot_messages,
                "captured_output_encoding": output_encoding,
                "captured_output": _encode_payload(output, output_encoding),
            }
        finally:
            try:
                if stream is not None:
                    stream.close()
            finally:
                if release or reserved_by_server:
                    client.release(device_id)

    def close_all_sessions(self) -> None:
        with self._lock:
            sessions = list(self._sessions.values())
            self._sessions.clear()

        for session in sessions:
            try:
                session.stream.close()
            except Exception:
                pass

            if session.reserved_by_server:
                try:
                    self._client_factory().release(session.device_id)
                except Exception:
                    pass

    def _get_session(self, session_id: str) -> _ManagedSession:
        with self._lock:
            session = self._sessions.get(session_id)

        if session is None:
            raise RemotePiError(f"unknown serial session: {session_id}")
        return session


def _json_resource(value: Any) -> str:
    return json.dumps(_serialize(value), indent=2, sort_keys=True)


def build_server(env: Mapping[str, str] | None = None) -> Any:
    try:
        from mcp.server.fastmcp import FastMCP
    except ModuleNotFoundError as exc:
        raise McpConfigurationError(
            "The MCP Python SDK is not installed. Install the package with "
            "`pip install 'remote-pi[mcp]'` or `pip install 'mcp[cli]'`."
        ) from exc

    service = RemotePiMcpService.from_env(env)
    atexit.register(service.close_all_sessions)

    mcp = FastMCP(
        "Remote Pi",
        instructions=(
            "Remote Pi exposes reservable lab hardware. "
            "Inspect devices first, reserve a device before power or serial operations, "
            "use run_serial_command for one-off UART interactions, and release reservations "
            "when you are done."
        ),
    )

    @mcp.resource("remote-pi://config")
    def config_resource() -> str:
        """Read the effective Remote Pi connection settings."""
        return _json_resource(service.status())

    @mcp.resource("remote-pi://devices")
    def devices_resource() -> str:
        """Read the current device inventory."""
        return _json_resource(service.list_devices())

    @mcp.resource("remote-pi://reservations")
    def reservations_resource() -> str:
        """Read the active reservation list."""
        return _json_resource(service.list_reservations())

    @mcp.tool()
    def server_status() -> dict[str, Any]:
        """Show the configured Remote Pi endpoint and open MCP-held UART sessions."""
        return service.status()

    @mcp.tool()
    def list_devices(
        tags: dict[str, str] | None = None,
        state: str | None = None,
    ) -> list[dict[str, Any]]:
        """List registered devices, optionally filtering by tags and state."""
        return service.list_devices(tags=tags, state=state)

    @mcp.tool()
    def list_reservations() -> list[dict[str, Any]]:
        """List active reservations."""
        return service.list_reservations()

    @mcp.tool()
    def reserve_device(
        device_id: int | None = None,
        tags: dict[str, str] | None = None,
    ) -> dict[str, Any]:
        """Reserve a device by id or by exact tag match."""
        return service.reserve_device(device_id=device_id, tags=tags)

    @mcp.tool()
    def release_device(device_id: int) -> dict[str, Any]:
        """Release a reservation you currently own."""
        return service.release_device(device_id)

    @mcp.tool()
    def power_device(device_id: int, action: PowerAction) -> dict[str, Any]:
        """Control power for a reserved device using on, off, or cycle."""
        return service.power_device(device_id, action)

    @mcp.tool()
    def run_serial_command(
        device_id: int,
        command: str,
        reserve: bool = False,
        release: bool = False,
        append_newline: bool = True,
        timeout_seconds: float = 1.0,
        max_bytes: int = 4096,
        input_encoding: BinaryEncoding = "utf-8",
        output_encoding: BinaryEncoding = "utf-8",
        baud_rate: int | None = None,
    ) -> dict[str, Any]:
        """Open UART, write one payload, read until quiet, then close the connection.

        If reserve is true, the reservation is held only for the duration of this call.
        """
        return service.run_serial_command(
            device_id=device_id,
            command=command,
            reserve=reserve,
            release=release,
            append_newline=append_newline,
            timeout_seconds=timeout_seconds,
            max_bytes=max_bytes,
            input_encoding=input_encoding,
            output_encoding=output_encoding,
            baud_rate=baud_rate,
        )

    @mcp.tool()
    def open_serial_session(
        device_id: int,
        reserve: bool = False,
        baud_rate: int | None = None,
    ) -> dict[str, Any]:
        """Open a persistent UART session for multi-step interactions."""
        return service.open_serial_session(device_id=device_id, reserve=reserve, baud_rate=baud_rate)

    @mcp.tool()
    def write_serial_session(
        session_id: str,
        data: str,
        encoding: BinaryEncoding = "utf-8",
        append_newline: bool = False,
    ) -> dict[str, Any]:
        """Write data to an open UART session."""
        return service.write_serial_session(
            session_id=session_id,
            data=data,
            encoding=encoding,
            append_newline=append_newline,
        )

    @mcp.tool()
    def read_serial_session(
        session_id: str,
        timeout_seconds: float = 1.0,
        max_bytes: int = 4096,
        encoding: BinaryEncoding = "utf-8",
    ) -> dict[str, Any]:
        """Read bytes from an open UART session until the UART stays quiet."""
        return service.read_serial_session(
            session_id=session_id,
            timeout_seconds=timeout_seconds,
            max_bytes=max_bytes,
            encoding=encoding,
        )

    @mcp.tool()
    def close_serial_session(session_id: str, release: bool = False) -> dict[str, Any]:
        """Close an open UART session and optionally release its reservation."""
        return service.close_serial_session(session_id=session_id, release=release)

    @mcp.tool()
    def bootload_binary(
        device_id: int,
        binary_path: str,
        reserve: bool = False,
        release: bool = False,
        timeout_seconds: float = 10.0,
        capture_output_seconds: float = 1.0,
        max_output_bytes: int = 4096,
        output_encoding: BinaryEncoding = "utf-8",
    ) -> dict[str, Any]:
        """Upload a binary with the bootloader protocol and optionally capture initial output.

        If reserve is true, the reservation is held only for the duration of this call.
        """
        return service.bootload_binary(
            device_id=device_id,
            binary_path=binary_path,
            reserve=reserve,
            release=release,
            timeout_seconds=timeout_seconds,
            capture_output_seconds=capture_output_seconds,
            max_output_bytes=max_output_bytes,
            output_encoding=output_encoding,
        )

    return mcp


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description="Remote Pi MCP server")
    parser.add_argument(
        "--transport",
        choices=("stdio", "sse", "streamable-http"),
        default=os.environ.get("REMOTE_PI_MCP_TRANSPORT", "stdio"),
        help="MCP transport to use. stdio is the easiest choice for Claude/Codex-style clients.",
    )
    parser.add_argument(
        "--host",
        default=os.environ.get("REMOTE_PI_MCP_HOST"),
        help="Optional host override for HTTP-based transports.",
    )
    parser.add_argument(
        "--port",
        type=int,
        default=int(os.environ["REMOTE_PI_MCP_PORT"]) if "REMOTE_PI_MCP_PORT" in os.environ else None,
        help="Optional port override for HTTP-based transports.",
    )
    args = parser.parse_args(argv)

    server = build_server()
    if args.host:
        server.settings.host = args.host
    if args.port is not None:
        server.settings.port = args.port

    if args.transport == "stdio":
        server.run()
    else:
        server.run(transport=args.transport)


if __name__ == "__main__":
    main()
