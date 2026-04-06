from __future__ import annotations

import os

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

    print("registered devices:")
    devices = client.list_devices()
    for device in devices:
        print(
            f"- id={device.id} state={device.state} "
            f"name={device.name or '-'} tty={device.tty_path or '-'} tags={device.tags}"
        )

    if not devices:
        raise SystemExit("no registered devices found")

    online = next((device for device in devices if device.state == "online"), None)
    if online is None:
        raise SystemExit("no online device available to reserve")

    reservation = client.reserve(device_id=online.id)
    print(
        f"reserved device {reservation.device_id} "
        f"({reservation.device_name or online.device_key})"
    )

    try:
        print("cycling power...")
        client.power(online.id, "cycle")

        print("powering back on explicitly...")
        client.power(online.id, "on")
    finally:
        client.release(online.id)
        print(f"released device {online.id}")


if __name__ == "__main__":
    main()
