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
    target_tag = os.environ.get("REMOTE_PI_TAG_BOARD")

    if target_tag:
        reservation = client.reserve(tags={"board": target_tag})
        print(f"reserved device by tag board={target_tag}: {reservation.device_id}")
    else:
        devices = client.list_devices()
        online = next((device for device in devices if device.state == "online"), None)
        if online is None:
            raise SystemExit("no online device available to reserve")
        reservation = client.reserve(device_id=online.id)
        print(f"reserved device by id: {reservation.device_id}")

    stream = client.connect(reservation.device_id)
    try:
        stream.write(b"ping\n")
        reply = stream.read()
        print(f"received {reply!r}")
    finally:
        stream.close()
        client.release(reservation.device_id)
        print(f"released device {reservation.device_id}")


if __name__ == "__main__":
    main()
