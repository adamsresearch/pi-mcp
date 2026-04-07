"""Hardware integration tests via the Python SDK.

Bootloads echo.img onto a real Pi, verifies echo, power-cycles, and repeats.

    REMOTE_PI_TEST_URL=http://localhost:3000 \
    REMOTE_PI_TEST_KEY=rp_... \
    REMOTE_PI_TEST_DEVICE_ID=1 \
      python -m pytest integration-tests/python/ -v
"""

from __future__ import annotations

import time
from pathlib import Path

from remote_pi.bootloader import bootload
from remote_pi.client import RemotePiClient

ECHO_IMG = (Path(__file__).resolve().parents[1] / "echo.img").read_bytes()


def _wait_present(client: RemotePiClient, device_id: int, timeout: float = 15.0) -> None:
    deadline = time.monotonic() + timeout
    while True:
        devices = client.list_devices()
        if any(d.id == device_id and d.state in {"online", "reserved"} for d in devices):
            return
        if time.monotonic() > deadline:
            raise TimeoutError(f"device {device_id} did not come back online within {timeout}s")
        time.sleep(0.5)


def _cycle_and_wait(client: RemotePiClient, device_id: int) -> None:
    client.power(device_id, "cycle")
    _wait_present(client, device_id)


def test_bootload_echo_and_power_cycle(server: dict) -> None:
    client = RemotePiClient(server["base_url"], server["api_key"])
    device_id = server["device_id"]

    # Reserve.
    client.reserve(device_id=device_id)

    # Start from a fresh boot state before the first bootload attempt.
    _cycle_and_wait(client, device_id)

    # Connect, bootload, and echo.
    stream = client.connect(device_id)
    stream = bootload(stream, ECHO_IMG)
    # BOOT_SUCCESS arrives before the loaded image has necessarily reinitialized UART.
    time.sleep(1.0)

    payload = b"hello from python sdk\n"
    stream.write(payload)
    echo = stream.read()
    assert echo == payload, f"expected {payload!r}, got {echo!r}"
    stream.close()

    # Power cycle.
    _cycle_and_wait(client, device_id)

    # Bootload and echo again after power cycle.
    stream = client.connect(device_id)
    stream = bootload(stream, ECHO_IMG)
    # Give the freshly loaded image time to reach its echo loop before sending data.
    time.sleep(1.0)

    payload = b"post-cycle ping\n"
    stream.write(payload)
    echo = stream.read()
    assert echo == payload
    stream.close()

    # Release.
    client.release(device_id)
