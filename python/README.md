# remote-pi

Python client package for the Remote Pi service.

## Install

```bash
pip install remote-pi
```

Or from this repo:

```bash
cd python
pip install -e .
```

## Quick Start

```python
from remote_pi import RemotePiClient

client = RemotePiClient("http://127.0.0.1:3000", "rp_...")
```

## Common Operations

### 1. Device Enumeration

```python
from remote_pi import RemotePiClient

client = RemotePiClient("http://127.0.0.1:3000", "rp_...")

for device in client.list_devices():
    print(device.id, device.state, device.name, device.tags, device.tty_path)
```

Filter by tags:

```python
devices = client.list_devices(tags={"board": "pi-1"})
```

### 2. Device Reservation

Reserve a specific device:

```python
reservation = client.reserve(device_id=12)
print(reservation.device_id, reservation.username)
```

Reserve the first online device matching tags:

```python
reservation = client.reserve(tags={"board": "pi-1"})
```

Release it later:

```python
client.release(reservation.device_id)
```

### 3. Power Control

Power actions are `on`, `off`, and `cycle`:

```python
client.power(12, "off")
client.power(12, "on")
client.power(12, "cycle")
```

In practice you should only do this while you own the reservation:

```python
reservation = client.reserve(device_id=12)
try:
    client.power(12, "cycle")
finally:
    client.release(12)
```

### 4. Streaming

```python
reservation = client.reserve(device_id=12)
stream = client.connect(12)

try:
    stream.write(b"help\n")
    reply = stream.read()
    print(reply)
finally:
    stream.close()
    client.release(12)
```

`UartStream.read()` blocks until it receives serial bytes. Control/status websocket messages are handled internally.

## Example Scripts

Two runnable examples are included in `examples/device_management.py` and `examples/streaming.py`.

Run them like this:

```bash
export REMOTE_PI_SERVER=http://127.0.0.1:3000
export REMOTE_PI_KEY=rp_...
python examples/device_management.py
python examples/streaming.py
```

`examples/streaming.py` also accepts `REMOTE_PI_TAG_BOARD=<value>` to reserve by tag instead of by explicit device id lookup.
