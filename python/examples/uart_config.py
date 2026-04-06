"""Demonstrate changing UART baud rate on a live connection.

Usage:
    export REMOTE_PI_SERVER=http://127.0.0.1:3000
    export REMOTE_PI_KEY=rp_...
    python examples/uart_config.py
"""

from __future__ import annotations

import json
import os
import time

from remote_pi import RemotePiClient


def require_env(name: str) -> str:
    value = os.environ.get(name)
    if not value:
        raise SystemExit(f"missing required environment variable: {name}")
    return value


def main() -> None:
    client = RemotePiClient(
        require_env("REMOTE_PI_SERVER"),
        require_env("REMOTE_PI_KEY"),
    )

    devices = client.list_devices()
    online = next((d for d in devices if d.state == "online"), None)
    if online is None:
        raise SystemExit("no online device available")

    reservation = client.reserve(device_id=online.id)
    device_id = reservation.device_id
    print(f"reserved device {device_id}")

    stream = client.connect(device_id)
    try:
        # Default baud rate is 115200.
        # Send a control message to switch to 460800.
        print("requesting baud rate change to 460800...")
        stream.send_control({"type": "set_uart", "baud_rate": 460800})

        # Wait for the uart_configured acknowledgment.
        # The server reopens the serial port at the new baud rate
        # and sends back: {"type": "uart_configured", "baud_rate": 460800}
        while True:
            data = stream._ws.recv()
            if isinstance(data, str):
                msg = json.loads(data)
                if msg.get("type") == "uart_configured":
                    print(f"server confirmed baud rate: {msg['baud_rate']}")
                    break
                elif msg.get("type") == "error":
                    raise RuntimeError(msg.get("message", data))
            # binary frames are serial data — skip them here

        # Now communicating at 460800 baud.
        # You can read/write serial data as usual.
        print("connection is now at 460800 baud")
        stream.write(b"hello at high speed\n")
        time.sleep(0.5)
    finally:
        stream.close()
        client.release(device_id)
        print(f"released device {device_id}")


if __name__ == "__main__":
    main()
