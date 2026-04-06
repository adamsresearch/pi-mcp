"""Upload a binary to a Raspberry Pi via the bootloader protocol.

Usage:
    export REMOTE_PI_SERVER=http://127.0.0.1:3000
    export REMOTE_PI_KEY=rp_...
    python examples/bootloading.py path/to/hello.bin

Optionally set REMOTE_PI_TAG_BOARD to reserve by tag instead of picking
the first online device.
"""

from __future__ import annotations

import os
import sys

from remote_pi import RemotePiClient, bootload


def require_env(name: str) -> str:
    value = os.environ.get(name)
    if not value:
        raise SystemExit(f"missing required environment variable: {name}")
    return value


def main() -> None:
    if len(sys.argv) < 2:
        raise SystemExit(f"usage: {sys.argv[0]} <binary>")

    binary_path = sys.argv[1]
    code = open(binary_path, "rb").read()
    print(f"loaded {binary_path} ({len(code)} bytes)")

    client = RemotePiClient(
        require_env("REMOTE_PI_SERVER"),
        require_env("REMOTE_PI_KEY"),
    )

    # Reserve a device
    target_tag = os.environ.get("REMOTE_PI_TAG_BOARD")
    if target_tag:
        reservation = client.reserve(tags={"board": target_tag})
    else:
        devices = client.list_devices()
        online = next((d for d in devices if d.state == "online"), None)
        if online is None:
            raise SystemExit("no online device available")
        reservation = client.reserve(device_id=online.id)

    device_id = reservation.device_id
    print(f"reserved device {device_id}")

    try:
        stream = client.connect(device_id)

        # Run the bootloader protocol
        stream = bootload(
            stream,
            code,
            timeout=10.0,
            on_print=lambda msg: print(f"[pi] {msg.decode(errors='replace')}"),
        )
        print("boot successful!")

        # Echo pi output until the stream closes
        print("--- pi output ---")
        try:
            while True:
                data = stream.read()
                sys.stdout.buffer.write(data)
                sys.stdout.buffer.flush()
        except Exception:
            pass
    finally:
        client.release(device_id)
        print(f"\nreleased device {device_id}")


if __name__ == "__main__":
    main()
