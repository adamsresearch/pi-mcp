from __future__ import annotations

from pathlib import Path
from typing import Any

import pytest

from remote_pi.client import RemotePiError
from remote_pi.mcp_server import RemotePiMcpService, ServerConfig, _decode_payload, _encode_payload


class FakeWs:
    def __init__(self) -> None:
        self.timeout: float | None = None

    def settimeout(self, timeout: float | None) -> None:
        self.timeout = timeout

    def gettimeout(self) -> float | None:
        return self.timeout


class FakeStream:
    def __init__(self, reads: list[bytes] | None = None) -> None:
        self._reads = list(reads or [])
        self._ws = FakeWs()
        self.closed = False
        self.writes: list[bytes] = []
        self.controls: list[dict[str, Any]] = []

    def read(self) -> bytes:
        if not self._reads:
            raise TimeoutError("stream went quiet")
        return self._reads.pop(0)

    def write(self, data: bytes) -> None:
        self.writes.append(data)

    def send_control(self, message: dict[str, Any]) -> None:
        self.controls.append(message)

    def close(self) -> None:
        self.closed = True


class FailingCloseStream(FakeStream):
    def close(self) -> None:
        self.closed = True
        raise RuntimeError("close failed")


class FakeClient:
    def __init__(self, stream: FakeStream) -> None:
        self.stream = stream
        self.reserve_calls: list[dict[str, Any]] = []
        self.release_calls: list[int] = []
        self.connect_calls: list[int] = []
        self.power_calls: list[tuple[int, str]] = []

    def list_devices(self, tags: dict[str, str] | None = None) -> list[dict[str, Any]]:
        return [
            {"id": 1, "name": "pi-a", "state": "online", "tags": {"board": "pi-1"}},
            {"id": 2, "name": "pi-b", "state": "reserved", "tags": {"board": "pi-2"}},
        ]

    def reservations(self) -> list[dict[str, Any]]:
        return [{"device_id": 2, "username": "lab-user"}]

    def reserve(
        self,
        device_id: int | None = None,
        tags: dict[str, str] | None = None,
    ) -> dict[str, Any]:
        call = {"device_id": device_id, "tags": tags}
        self.reserve_calls.append(call)
        return {"device_id": device_id or 1, "username": "lab-user"}

    def release(self, device_id: int) -> None:
        self.release_calls.append(device_id)

    def connect(self, device_id: int) -> FakeStream:
        self.connect_calls.append(device_id)
        return self.stream

    def power(self, device_id: int, action: str) -> None:
        self.power_calls.append((device_id, action))


def _service_for(client: FakeClient) -> RemotePiMcpService:
    config = ServerConfig(base_url="http://127.0.0.1:3000", api_key="rp_test_key")
    return RemotePiMcpService(client_factory=lambda: client, config=config)


def test_server_config_requires_env() -> None:
    with pytest.raises(RuntimeError, match="REMOTE_PI_SERVER"):
        ServerConfig.from_env({"REMOTE_PI_KEY": "rp_test"})


def test_binary_payload_helpers_round_trip() -> None:
    payload = "hello"
    assert _encode_payload(_decode_payload(payload, "utf-8"), "utf-8") == payload
    assert _encode_payload(_decode_payload("6869", "hex"), "hex") == "6869"
    assert _encode_payload(_decode_payload("aGk=", "base64"), "base64") == "aGk="


def test_run_serial_command_reserves_reads_and_releases() -> None:
    stream = FakeStream(reads=[b"pong"])
    client = FakeClient(stream)
    service = _service_for(client)

    result = service.run_serial_command(
        device_id=7,
        command="ping",
        reserve=True,
        release=True,
        append_newline=True,
    )

    assert result["device_id"] == 7
    assert result["output"] == "pong"
    assert stream.writes == [b"ping\n"]
    assert stream.closed is True
    assert client.reserve_calls == [{"device_id": 7, "tags": None}]
    assert client.release_calls == [7]


def test_run_serial_command_releases_even_if_close_fails() -> None:
    stream = FailingCloseStream(reads=[b"pong"])
    client = FakeClient(stream)
    service = _service_for(client)

    with pytest.raises(RuntimeError, match="close failed"):
        service.run_serial_command(device_id=7, command="ping", reserve=True, release=True)

    assert client.release_calls == [7]


def test_open_write_read_and_close_session() -> None:
    stream = FakeStream(reads=[b"hello", b" world"])
    client = FakeClient(stream)
    service = _service_for(client)

    opened = service.open_serial_session(device_id=9, reserve=False, baud_rate=115200)
    session_id = opened["session_id"]

    write_result = service.write_serial_session(session_id, "status", append_newline=True)
    read_result = service.read_serial_session(session_id, timeout_seconds=0.1, max_bytes=64)
    close_result = service.close_serial_session(session_id, release=False)

    assert opened["device_id"] == 9
    assert stream.controls == [{"type": "set_uart", "baud_rate": 115200}]
    assert write_result["bytes_written"] == len(b"status\n")
    assert read_result["data"] == "hello world"
    assert close_result["closed"] is True
    assert close_result["released_reservation"] is False
    assert stream.closed is True


def test_close_unknown_session_raises() -> None:
    service = _service_for(FakeClient(FakeStream()))

    with pytest.raises(RemotePiError, match="unknown serial session"):
        service.close_serial_session("uart-missing")


def test_bootload_binary_uploads_file_and_captures_output(
    monkeypatch: pytest.MonkeyPatch,
    tmp_path: Path,
) -> None:
    stream = FakeStream(reads=[b"hello from pi"])
    client = FakeClient(stream)
    service = _service_for(client)
    image_path = tmp_path / "hello.bin"
    image_path.write_bytes(b"\x01\x02\x03")

    seen: dict[str, Any] = {}

    def fake_bootload(fake_stream: FakeStream, code: bytes, **_: Any) -> FakeStream:
        seen["stream"] = fake_stream
        seen["code"] = code
        return fake_stream

    monkeypatch.setattr("remote_pi.mcp_server.bootload", fake_bootload)

    result = service.bootload_binary(
        device_id=12,
        binary_path=str(image_path),
        reserve=True,
        release=True,
        capture_output_seconds=0.1,
    )

    assert seen["stream"] is stream
    assert seen["code"] == b"\x01\x02\x03"
    assert result["binary_path"] == str(image_path.resolve())
    assert result["bytes_uploaded"] == 3
    assert result["captured_output"] == "hello from pi"
    assert client.release_calls == [12]
