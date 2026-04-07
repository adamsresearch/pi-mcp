# Remote Pi

Remote Pi is a device reservation system supporting remote access, USB VBUS power control, and bidirectional UART streaming.

There are three parts to this project
1. The web coordinator + SQLite DB
2. The CLI
3. The Rust & Python SDK

The web coordinator supports
- Device discovery & registration
- User management & API key creation
- UI & programmatic reservation of HW

## Quickstart

Start the production server:

```bash
cargo run -p remote-pi-web -- --admin-password changeme
```

This server expects `uhubctl` to be installed on the host. Only hubs that
`uhubctl` detects as supported smart hubs are supported.

On linux, install host permissions once so the service does not need to run as `root`:

```bash
sudo ./target/release/remote-pi-web setup
```

You might need to logout/login on Linux for group changes to take effect.

## Deployment

### systemd

Vendored example files live in `deploy/systemd/`.

Native binary service:

1. Build and install the binary: `cargo build --release -p remote-pi-web`
2. Copy `target/release/remote-pi-web` to `/usr/local/bin/remote-pi-web`
3. Copy [remote-pi.service](/home/shetaye/projects/stanford/englerverse/remote-pi/deploy/systemd/remote-pi.service) to `/etc/systemd/system/remote-pi.service`
4. Copy [remote-pi.env.example](/home/shetaye/projects/stanford/englerverse/remote-pi/deploy/systemd/remote-pi.env.example) to `/etc/remote-pi/remote-pi.env` and set a real `REMOTE_PI_ADMIN_PASSWORD`
5. Run `systemctl daemon-reload && systemctl enable --now remote-pi.service`

The native unit runs as `root` by default because the service needs serial-device access plus permission to invoke `uhubctl` for hub-port power control. If you install the upstream `uhubctl` udev rules and grant tty access to a non-root service user, you can lower the unit privileges.

### Docker

Build:

```bash
docker build -t remote-pi-web:latest .
```

Run:

```bash
docker run --rm \
  --name remote-pi \
  --network host \
  --privileged \
  -e REMOTE_PI_ADMIN_PASSWORD=change-me \
  -e REMOTE_PI_BIND=0.0.0.0:3000 \
  -e REMOTE_PI_DB_PATH=/var/lib/remote-pi/remote-pi.sqlite \
  -v remote-pi-data:/var/lib/remote-pi \
  -v /dev:/dev \
  -v /sys/bus/usb:/sys/bus/usb:ro \
  remote-pi-web:latest
```

The Docker example uses `--privileged` because the service needs both serial devices and USB hub control via `uhubctl`. If you want a narrower container profile, replace that with explicit `--device` rules for the tty and `/dev/bus/usb` nodes your lab host exposes.

## Bootloading

The SDK includes a bootloader that implements the unix side of the
CS140E bootloader protocol. See more [here](https://github.com/dddrrreee/cs140e-26win/blob/main/labs/6-bootloader/BOOTLOADER.md)

### CLI

```bash
remote-pi-cli bootload <device_id> path/to/hello.bin
```

The CLI reserves-then-connects automatically, runs the protocol, then
enters echo mode so the loaded program's output appears on your terminal.

## Caveats

Remote Pi requires `uhubctl` support for your hub and host. Please see [their repo](https://github.com/mvp/uhubctl) for setup/support instructions.

## Development

### Testing

Rust:

```bash
cargo test --workspace
```

Python:

```bash
cd python
python -m pytest
```

Hardware integration tests are documented in [integration-tests/README.md](/mnt/data/projects/stanford/englerverse/remote-pi/integration-tests/README.md).

### Repo Structure

```text
crates/device   USB discovery, serial, power control, mock backend
crates/web      Server, UI, DB, auth, routes, test server
crates/sdk      Rust API client + WebSocket stream wrapper
crates/cli      CLI built on the Rust SDK
python/         Python package, MCP server, and pytest suite
docs/api.yaml   OpenAPI description of the public API
```
