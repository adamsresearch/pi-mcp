"""Bootloader protocol implementation (unix side).

Uploads a binary to a Raspberry Pi running the bootloader kernel.img
over a Remote Pi UART stream.
"""

from __future__ import annotations

import struct
import time
from binascii import crc32
from typing import Callable, Optional

from .client import RemotePiError, UartStream

# Protocol opcodes
GET_PROG_INFO = 0x11112222
PUT_PROG_INFO = 0x33334444
GET_CODE = 0x55556666
PUT_CODE = 0x77778888
BOOT_SUCCESS = 0x9999AAAA
BOOT_ERROR = 0xBBBBCCCC
PRINT_STRING = 0xDDDDEEEE

ARM_BASE = 0x8000


class _BootloaderWire:
    """Low-level wire helpers for the bootloader protocol."""

    def __init__(self, stream: UartStream) -> None:
        self._stream = stream
        self._buf = bytearray()

    @property
    def stream(self) -> UartStream:
        return self._stream

    def get_u8(self) -> int:
        """Read one byte, refilling the buffer from the stream if needed."""
        if not self._buf:
            data = self._stream.read()
            self._buf.extend(data)
        byte = self._buf[0]
        del self._buf[0]
        return byte

    def get_u32_raw(self) -> int:
        """Read a 32-bit little-endian word (no boot_putk handling)."""
        b0 = self.get_u8()
        b1 = self.get_u8()
        b2 = self.get_u8()
        b3 = self.get_u8()
        return b0 | (b1 << 8) | (b2 << 16) | (b3 << 24)

    def get_op(self, on_print: Optional[Callable[[bytes], None]]) -> int:
        """Read a 32-bit opcode, handling PRINT_STRING inline.

        If PRINT_STRING is received, reads the null-terminated string,
        invokes the callback, and loops to get the next opcode.
        """
        while True:
            op = self.get_u32_raw()
            if op == PRINT_STRING:
                string_buf = bytearray()
                while True:
                    b = self.get_u8()
                    if b == 0:
                        break
                    string_buf.append(b)
                if on_print is not None:
                    on_print(bytes(string_buf))
                continue
            return op

    def put_u32(self, val: int) -> None:
        """Send a 32-bit little-endian word."""
        self._stream.write(struct.pack("<I", val))

    def put_bytes(self, data: bytes) -> None:
        """Send raw bytes."""
        self._stream.write(data)


def bootload(
    stream: UartStream,
    code: bytes,
    timeout: float = 10.0,
    arm_base: int = ARM_BASE,
    on_print: Optional[Callable[[bytes], None]] = None,
) -> UartStream:
    """Upload code to a pi via the bootloader protocol.

    Args:
        stream: Connected UartStream to the device.
        code: The binary to upload.
        timeout: Seconds to wait for GET_PROG_INFO from the pi.
        arm_base: Base address to load the code at.
        on_print: Callback for boot_putk print messages from the pi.

    Returns:
        The stream, ready for interaction with the loaded program.

    Raises:
        RemotePiError: On protocol errors or timeout.
    """
    code_crc = crc32(code) & 0xFFFFFFFF
    nbytes = len(code)
    wire = _BootloaderWire(stream)

    # Phase 1: Scan byte-by-byte for GET_PROG_INFO using a sliding window.
    target = struct.pack("<I", GET_PROG_INFO)
    window = bytearray(4)
    filled = 0
    deadline = time.monotonic() + timeout

    # Set a per-read timeout on the websocket so we don't block forever
    wire.stream._ws.settimeout(max(0.5, timeout))

    while True:
        if time.monotonic() >= deadline:
            raise RemotePiError("timeout waiting for GET_PROG_INFO")
        try:
            byte = wire.get_u8()
        except Exception:
            if time.monotonic() >= deadline:
                raise RemotePiError("timeout waiting for GET_PROG_INFO")
            continue

        if filled < 4:
            window[filled] = byte
            filled += 1
        else:
            window[:3] = window[1:]
            window[3] = byte

        if filled == 4 and bytes(window) == target:
            break

    # Phase 2: Send program info.
    wire.put_u32(PUT_PROG_INFO)
    wire.put_u32(arm_base)
    wire.put_u32(nbytes)
    wire.put_u32(code_crc)

    # Phase 3: Wait for GET_CODE, draining extra GET_PROG_INFO.
    # Restore a generous timeout for the protocol exchange.
    wire.stream._ws.settimeout(10.0)

    while True:
        op = wire.get_op(on_print)
        if op == BOOT_ERROR:
            raise RemotePiError("pi rejected program info")
        if op != GET_PROG_INFO:
            break

    if op != GET_CODE:
        raise RemotePiError(f"expected GET_CODE (0x{GET_CODE:08X}), got 0x{op:08X}")

    # Verify CRC echo
    echoed_crc = wire.get_u32_raw()
    if echoed_crc != code_crc:
        raise RemotePiError(
            f"CRC mismatch: sent 0x{code_crc:08X}, pi echoed 0x{echoed_crc:08X}"
        )

    # Phase 4: Send code.
    wire.put_u32(PUT_CODE)
    # Send in chunks to avoid one WebSocket frame per byte
    for i in range(0, len(code), 4096):
        wire.put_bytes(code[i : i + 4096])

    # Phase 5: Wait for BOOT_SUCCESS.
    op = wire.get_op(on_print)
    if op == BOOT_ERROR:
        raise RemotePiError("pi reported BOOT_ERROR after code transfer")
    if op != BOOT_SUCCESS:
        raise RemotePiError(
            f"expected BOOT_SUCCESS (0x{BOOT_SUCCESS:08X}), got 0x{op:08X}"
        )

    return wire.stream
