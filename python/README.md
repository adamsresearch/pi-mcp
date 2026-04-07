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

To install the MCP server as well:

```bash
cd python
pip install -e ".[mcp]"
```

## Quick Start

```python
from remote_pi import RemotePiClient

client = RemotePiClient("http://127.0.0.1:3000", "rp_...")
```

## MCP Server

The package includes a stdio-first MCP server built on the official Python MCP SDK.
That makes it easy to use from Claude, Codex, and other MCP clients without any HTTP
deployment step.

Set the server URL and API key in the environment, then run the server:

```bash
export REMOTE_PI_SERVER=http://127.0.0.1:3000
export REMOTE_PI_KEY=rp_...
remote-pi-mcp
```

Useful tools:

| Tool | Description |
|---|---|
| `list_devices` | Inspect devices, optionally by tag or state |
| `reserve_device` / `release_device` | Manage reservations |
| `power_device` | Power `on`, `off`, or `cycle` a reserved device |
| `run_serial_command` | One-shot UART write/read for simple commands |
| `open_serial_session` / `write_serial_session` / `read_serial_session` / `close_serial_session` | Multi-step UART workflows |
| `bootload_binary` | Upload a binary with the bootloader protocol |

Useful resources:

| Resource | Description |
|---|---|
| `remote-pi://config` | Effective connection settings |
| `remote-pi://devices` | Current device inventory |
| `remote-pi://reservations` | Active reservation list |

### Claude / Codex Style Config

For clients that launch MCP servers over `stdio`, the important part is the command
plus the two environment variables:

```json
{
  "mcpServers": {
    "remote-pi": {
      "command": "remote-pi-mcp",
      "env": {
        "REMOTE_PI_SERVER": "http://127.0.0.1:3000",
        "REMOTE_PI_KEY": "rp_..."
      }
    }
  }
}
```

The surrounding wrapper differs by client, but this `command` + `env` block is the
piece you want whether you are configuring Claude Desktop/Code or another stdio MCP
host such as Codex.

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

### 5. UART Configuration

Change the baud rate on a live connection by sending a control message:

```python
stream = client.connect(device_id)
stream.send_control({"type": "set_uart", "baud_rate": 460800})
```

The server closes and reopens the serial port at the new baud rate, then sends back a `{"type": "uart_configured", "baud_rate": 460800}` acknowledgment.

### 6. Bootloading

Upload a binary to a Raspberry Pi running the bootloader `kernel.img`:

```python
from remote_pi import RemotePiClient, bootload

client = RemotePiClient("http://127.0.0.1:3000", "rp_...")
reservation = client.reserve(device_id=12)
stream = client.connect(12)

code = open("hello.bin", "rb").read()

try:
    stream = bootload(
        stream,
        code,
        timeout=10.0,
        on_print=lambda msg: print(f"[pi] {msg.decode(errors='replace')}"),
    )
    print("boot successful!")

    # Read output from the loaded program
    while True:
        data = stream.read()
        print(data.decode(errors="replace"), end="")
finally:
    client.release(12)
```

The `bootload()` function implements the full bootloader protocol:
- Waits for `GET_PROG_INFO` from the pi (with configurable timeout)
- Sends program info (address, size, CRC32)
- Transfers the code
- Waits for `BOOT_SUCCESS`
- Returns the stream for interaction with the loaded program

The `on_print` callback receives `boot_putk` messages the pi sends during the protocol.

## Example Scripts

Runnable examples are in `examples/`:

| Script | Description |
|---|---|
| `device_management.py` | List devices, reserve, power control |
| `streaming.py` | Connect to a device and send/receive serial data |
| `bootloading.py` | Upload a binary via the bootloader protocol |
| `uart_config.py` | Change baud rate on a live connection |

Run them like this:

```bash
export REMOTE_PI_SERVER=http://127.0.0.1:3000
export REMOTE_PI_KEY=rp_...
python examples/bootloading.py path/to/hello.bin
```

`streaming.py` and `bootloading.py` also accept `REMOTE_PI_TAG_BOARD=<value>` to reserve by tag.
