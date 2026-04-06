"""Tests for the bootloader protocol implementation.

Uses a mock UartStream that simulates the pi side of the protocol.
"""

from __future__ import annotations

import struct
from binascii import crc32
from collections import deque
from typing import Callable, Optional

from remote_pi.bootloader import (
    ARM_BASE,
    BOOT_ERROR,
    BOOT_SUCCESS,
    GET_CODE,
    GET_PROG_INFO,
    PRINT_STRING,
    PUT_CODE,
    PUT_PROG_INFO,
    bootload,
)
from remote_pi.client import RemotePiError, UartStream

import pytest


class MockPiStream:
    """A mock UartStream that simulates the pi side of the bootloader protocol."""

    def __init__(self, pi_handler: Callable[[MockPiStream], None]) -> None:
        self._recv_queue: deque[bytes] = deque()
        self._sent: bytearray = bytearray()
        self._closed = False

        # Run the pi handler to set up the response sequence
        pi_handler(self)

    # --- Pi-side helpers (used by the handler to enqueue responses) ---

    def enqueue(self, data: bytes) -> None:
        """Enqueue data that the client will receive on read()."""
        self._recv_queue.append(data)

    def enqueue_u32(self, val: int) -> None:
        self.enqueue(struct.pack("<I", val))

    def enqueue_string(self, s: str) -> None:
        """Enqueue a PRINT_STRING message."""
        self.enqueue_u32(PRINT_STRING)
        self.enqueue(s.encode() + b"\0")

    # --- UartStream interface (called by the bootloader) ---

    def read(self) -> bytes:
        if not self._recv_queue:
            raise RemotePiError("mock stream: no more data")
        return self._recv_queue.popleft()

    def write(self, data: bytes) -> None:
        self._sent.extend(data)

    def send_control(self, message: dict) -> None:
        pass

    def close(self) -> None:
        self._closed = True

    # --- Test assertion helpers ---

    @property
    def sent_bytes(self) -> bytes:
        return bytes(self._sent)

    # Allow setting websocket timeout (no-op for mock)
    class _FakeWs:
        def settimeout(self, t: float) -> None:
            pass

    _ws = _FakeWs()


def _standard_pi(code: bytes):
    """Returns a handler that implements the standard pi bootloader protocol."""
    code_crc = crc32(code) & 0xFFFFFFFF

    def handler(mock: MockPiStream) -> None:
        # Phase 1: Pi sends GET_PROG_INFO
        mock.enqueue_u32(GET_PROG_INFO)

        # Phase 2: Unix sends PUT_PROG_INFO + args (we don't control this)
        # Phase 3: Pi sends GET_CODE + crc echo
        mock.enqueue_u32(GET_CODE)
        mock.enqueue_u32(code_crc)

        # Phase 4: Unix sends PUT_CODE + code bytes
        # Phase 5: Pi sends BOOT_SUCCESS
        mock.enqueue_u32(BOOT_SUCCESS)

    return handler


def test_bootloader_success() -> None:
    code = b"test binary payload"
    mock = MockPiStream(_standard_pi(code))

    result = bootload(mock, code, timeout=5.0)  # type: ignore[arg-type]
    assert result is mock

    # Verify what was sent
    sent = mock.sent_bytes
    expected = bytearray()
    expected.extend(struct.pack("<I", PUT_PROG_INFO))
    expected.extend(struct.pack("<I", ARM_BASE))
    expected.extend(struct.pack("<I", len(code)))
    expected.extend(struct.pack("<I", crc32(code) & 0xFFFFFFFF))
    expected.extend(struct.pack("<I", PUT_CODE))
    expected.extend(code)
    assert sent == bytes(expected)


def test_bootloader_with_prints() -> None:
    code = b"another binary"
    code_crc = crc32(code) & 0xFFFFFFFF

    def handler(mock: MockPiStream) -> None:
        mock.enqueue_u32(GET_PROG_INFO)
        mock.enqueue_string("checking info")
        mock.enqueue_u32(GET_CODE)
        mock.enqueue_u32(code_crc)
        mock.enqueue_string("code ok")
        mock.enqueue_u32(BOOT_SUCCESS)

    mock = MockPiStream(handler)
    prints: list[bytes] = []
    bootload(mock, code, timeout=5.0, on_print=prints.append)  # type: ignore[arg-type]

    assert len(prints) == 2
    assert prints[0] == b"checking info"
    assert prints[1] == b"code ok"


def test_bootloader_boot_error() -> None:
    code = b"some code"

    def handler(mock: MockPiStream) -> None:
        mock.enqueue_u32(GET_PROG_INFO)
        mock.enqueue_u32(BOOT_ERROR)

    mock = MockPiStream(handler)
    with pytest.raises(RemotePiError, match="rejected"):
        bootload(mock, code, timeout=5.0)  # type: ignore[arg-type]


def test_bootloader_crc_mismatch() -> None:
    code = b"some code"
    wrong_crc = (crc32(code) & 0xFFFFFFFF) + 1

    def handler(mock: MockPiStream) -> None:
        mock.enqueue_u32(GET_PROG_INFO)
        mock.enqueue_u32(GET_CODE)
        mock.enqueue_u32(wrong_crc)

    mock = MockPiStream(handler)
    with pytest.raises(RemotePiError, match="CRC mismatch"):
        bootload(mock, code, timeout=5.0)  # type: ignore[arg-type]


def test_bootloader_garbage_before_get_prog_info() -> None:
    code = b"test"
    code_crc = crc32(code) & 0xFFFFFFFF

    def handler(mock: MockPiStream) -> None:
        # Garbage before the real GET_PROG_INFO
        mock.enqueue(b"\xDE\xAD\xBE\xEF\x00\x01\x02")
        mock.enqueue_u32(GET_PROG_INFO)
        mock.enqueue_u32(GET_CODE)
        mock.enqueue_u32(code_crc)
        mock.enqueue_u32(BOOT_SUCCESS)

    mock = MockPiStream(handler)
    bootload(mock, code, timeout=5.0)  # type: ignore[arg-type]


def test_bootloader_drains_extra_get_prog_info() -> None:
    code = b"test"
    code_crc = crc32(code) & 0xFFFFFFFF

    def handler(mock: MockPiStream) -> None:
        mock.enqueue_u32(GET_PROG_INFO)
        # Pi sent extra GET_PROG_INFO before it received our reply
        mock.enqueue_u32(GET_PROG_INFO)
        mock.enqueue_u32(GET_PROG_INFO)
        mock.enqueue_u32(GET_CODE)
        mock.enqueue_u32(code_crc)
        mock.enqueue_u32(BOOT_SUCCESS)

    mock = MockPiStream(handler)
    bootload(mock, code, timeout=5.0)  # type: ignore[arg-type]
