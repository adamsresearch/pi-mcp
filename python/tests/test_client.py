from remote_pi import RemotePiClient


def test_client_methods(server: dict[str, str]) -> None:
    client = RemotePiClient(server["base_url"], server["api_key"])

    devices = client.list_devices()
    assert len(devices) == 1
    assert devices[0].state == "online"

    reservation = client.reserve(device_id=devices[0].id)
    assert reservation.device_id == devices[0].id

    reservations = client.reservations()
    assert len(reservations) == 1

    client.power(devices[0].id, "cycle")
    client.release(devices[0].id)

    created = client.create_api_key("python")
    assert created.key
    client.revoke_api_key(created.id)
