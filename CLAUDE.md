# Remote Pi

Multi-device lab host for managing USB-serial boards connected to a central hub. Provides web UI, REST API, WebSocket serial terminal, device discovery, power control (via `uhubctl`), and a reservation system.

## Tech Stack

- **Backend:** Rust (edition 2021), Axum 0.7, SQLite (rusqlite bundled), Tokio
- **Frontend:** Server-side rendered HTML via Maud templates
- **Clients:** Rust SDK (`crates/sdk/`), CLI (`crates/cli/`), Python (`python/`)
- **Deploy:** Docker (multi-stage), systemd service files

## Project Layout

```
crates/
  device/     # Hardware abstraction: USB discovery, serial, power control
  web/        # HTTP server, routes, auth, DB, state, UI templates
  sdk/        # Rust client library
  cli/        # Command-line client
python/       # Python client library
deploy/       # systemd units, env example
docs/         # OpenAPI spec (api.yaml)
```

## Build & Run

```bash
cargo build                                          # dev build
cargo run -p remote-pi-web -- --admin-password X     # run server
cargo run -p remote-pi-web --bin test_server          # mock server (no hardware)
cargo test --workspace                                # all Rust tests
cd python && python -m pytest                         # Python tests
```

Key env vars: `REMOTE_PI_BIND`, `REMOTE_PI_DB_PATH`, `REMOTE_PI_ADMIN_PASSWORD`, `RUST_LOG`

## Architecture Notes

- `AppState` (state.rs) is the central state holder: DB, DeviceManager, sessions (DashMap), reservations (DashMap)
- Auth: session cookies for UI, Bearer token API keys for API. Passwords hashed with Argon2.
- Device states: Online (detected), Offline (registered but not detected), Reserved (owned by user)
- Power control uses a three-tier coordinator pattern: cached scan -> fresh scan -> last known state, enabling power control even for temporarily offline devices
- WebSocket serial bridge: binary frames = serial data, text frames = JSON control messages
- WebSocket control messages: `power` (on/off/cycle), `set_uart` (baud rate change via close-and-reopen)
- Server responses: `status`, `error`, `uart_configured`
- SDK bootloader module (`crates/sdk/src/bootloader.rs`): implements the unix side of the CS140E bootloader protocol (GET_PROG_INFO/PUT_PROG_INFO/GET_CODE/PUT_CODE/BOOT_SUCCESS, CRC32, boot_putk handling)
- Python bootloader (`python/remote_pi/bootloader.py`): mirrors the Rust implementation
- CLI `bootload` command: uploads a binary then enters echo mode
- `MockDeviceBackend` supports custom serial handlers via `with_serial_handler()` for protocol-level testing (e.g. pi simulator)
- Routes: UI handlers have `_via_ui` suffix; API handlers are plain names
- Testing uses a mock device backend (`--features test-support`)
