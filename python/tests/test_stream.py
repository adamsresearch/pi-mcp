from remote_pi import RemotePiClient


def test_stream_echoes_bytes(server: dict[str, str]) -> None:
    client = RemotePiClient(server["base_url"], server["api_key"])
    device = client.list_devices()[0]
    client.reserve(device_id=device.id)

    stream = client.connect(device.id)
    try:
        stream.write(b"ping")
        assert stream.read() == b"ping"
    finally:
        stream.close()
        client.release(device.id)
