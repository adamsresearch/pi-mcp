# Remote Pi

Remote Pi is a multi-device lab host for USB-serial boards that can also
switch upstream hub power per port. It provides:

- an `axum` web server with session and API-key auth
- USB/device discovery and `uhubctl`-based hub power control
- a Rust SDK and CLI
- a Python client
- integration tests around HTTP and WebSocket device access

## Workspace

```text
crates/device   USB discovery, serial, power control, mock backend
crates/web      Server, UI, DB, auth, routes, test server
crates/sdk      Rust API client + WebSocket stream wrapper
crates/cli      CLI built on the Rust SDK
python/         Python package and pytest suite
docs/api.yaml   OpenAPI description of the public API
```

## Running

Start the production server:

```bash
cargo run -p remote-pi-web -- --admin-password changeme
```

This server expects `uhubctl` to be installed on the host. Only hubs that
`uhubctl` detects as supported smart hubs are supported for power control.

Install host permissions once so the service does not need to run as `root`:

```bash
sudo ./target/release/remote-pi-web setup
```

For a mock-backed local server with one online device, useful for Python
tests and manual experimentation:

```bash
cargo run -p remote-pi-web --bin test_server
```

## Deployment

### systemd

Vendored example files live in `deploy/systemd/`.

Native binary service:

1. Build and install the binary: `cargo build --release -p remote-pi-web`
2. Copy `target/release/remote-pi-web` to `/usr/local/bin/remote-pi-web`
3. Copy [remote-pi.service](/home/shetaye/projects/stanford/englerverse/remote-pi/deploy/systemd/remote-pi.service) to `/etc/systemd/system/remote-pi.service`
4. Copy [remote-pi.env.example](/home/shetaye/projects/stanford/englerverse/remote-pi/deploy/systemd/remote-pi.env.example) to `/etc/remote-pi/remote-pi.env` and set a real `REMOTE_PI_ADMIN_PASSWORD`
5. Run `systemctl daemon-reload && systemctl enable --now remote-pi.service`

Container-managed service:

1. Build the image: `docker build -t remote-pi-web:latest .`
2. Copy [remote-pi-docker.service](/home/shetaye/projects/stanford/englerverse/remote-pi/deploy/systemd/remote-pi-docker.service) to `/etc/systemd/system/remote-pi-docker.service`
3. Reuse `/etc/remote-pi/remote-pi.env`
4. Run `systemctl daemon-reload && systemctl enable --now remote-pi-docker.service`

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

## Testing

Rust:

```bash
cargo test --workspace
```

Python:

```bash
cd python
python -m pytest
```
