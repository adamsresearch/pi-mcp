# Remote Pi

## Idea

The research group mostly works with Raspberry Pis today, but the
system should not assume Pi-specific hardware. The host machine should
manage any board or device that:

1. appears to the OS as a USB-backed serial device (USB-TTL / tty-backed)
2. sits below a USB hub whose per-port power switching can be queried
   and driven from the OS

That keeps the hardware contract narrow: if the host can discover a
serial endpoint and can power-cycle the upstream hub port from software,
the device is eligible.

Researchers want to programmatically and interactively access these
devices from anywhere (their AI agents, their terminal, their Jupyter
notebooks, etc.).

We would like to
- colocate many lab devices on a single machine with externally powered USB hubs
- give researchers remote access to the devices with similar capabilities as if the device were plugged into their own machine
- have researchers "check out" devices for remote access (dynamic allocation)
- support search and selection out of the inventory by properties such as:
  - board type / family
  - attached peripherals
  - test image / SD card / firmware notes
  - arbitrary tags

## Decisions

| Decision | Choice | Rationale |
|---|---|---|
| Web framework | **axum** | Modern, async, tower middleware, good WebSocket support |
| CLI placement | **Separate crate** | Clean client/server separation |
| Reservation timeout | **None** | Explicit release only; keeps it simple |
| Access model | **Bootstrap admin + standard users** | No open self-signup; one admin manages user creation through the web UI |
| Bootstrap auth | **Auto-create `admin` on startup** | Gives first-login access without a manual DB step |
| Managed device definition | **Any USB serial device under a per-port-switchable hub** | Works for arbitrary boards as long as serial I/O and power control are OS-discoverable |
| DB library | **rusqlite** | SQLite, synchronous is fine, less ceremony than sqlx |
| Serial crate | **tokio-serial** | Async serial I/O, integrates with tokio runtime |
| Password hashing | **argon2** | Current best practice for password storage |
| API key format | **Random 32-byte, base64url** | Stored as argon2 hash, displayed once on creation |

## Project Structure

```text
remote-pi/
├── Cargo.toml                  # workspace manifest
├── PLAN.md
├── CLAUDE.md
├── docs/
│   └── api.yaml                # OpenAPI 3.1 spec for the public API surface
├── crates/
│   ├── web/
│   │   ├── Cargo.toml
│   │   ├── build.rs            # tailwind CSS compilation
│   │   ├── migrations/         # SQL migration files
│   │   ├── static/             # tailwind output, htmx.min.js
│   │   └── src/
│   │       ├── main.rs         # entry point, server startup
│   │       ├── config.rs       # CLI args / env config for the server
│   │       ├── db.rs           # rusqlite connection pool, migrations
│   │       ├── auth.rs         # password hashing, API key validation, session extraction
│   │       ├── bootstrap.rs    # ensure the bootstrap admin exists
│   │       ├── state.rs        # AppState: db pool, reservation map, device manager
│   │       ├── error.rs        # unified error type -> HTTP responses
│   │       └── routes/
│   │           ├── mod.rs      # router assembly
│   │           ├── auth.rs     # POST /api/login, /api/logout, GET /api/me
│   │           ├── devices.rs  # GET/POST/PUT/DELETE /api/devices
│   │           ├── reserve.rs  # POST /api/reserve, /api/release, GET /api/reservations
│   │           ├── connect.rs  # WS /api/devices/{id}/connect, POST /api/devices/{id}/power
│   │           ├── keys.rs     # POST/GET/DELETE /api/keys
│   │           ├── users.rs    # admin-only UI-backed user management
│   │           └── ui.rs       # maud HTML pages
│   ├── device/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs          # public API: DeviceManager
│   │       ├── discovery.rs    # sysfs / udev enumeration for eligible USB devices
│   │       ├── serial.rs       # async serial port open/read/write
│   │       └── power.rs        # USB hub port power control via ioctl
│   ├── sdk/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs          # Client struct, builder
│   │       ├── models.rs       # Device, Reservation, ApiKey, User DTOs
│   │       ├── error.rs        # SDK error types
│   │       └── stream.rs       # WebSocket UART stream wrapper
│   └── cli/
│       ├── Cargo.toml
│       └── src/
│           └── main.rs         # clap CLI, uses sdk
├── python/
│   ├── pyproject.toml
│   └── remote_pi/
│       ├── __init__.py
│       ├── client.py           # RemotePiClient (requests + websockets)
│       └── models.py           # dataclasses mirroring SDK models
└── .gitignore
```

## Database Schema

```sql
CREATE TABLE users (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    username TEXT    UNIQUE NOT NULL,
    pw_hash  TEXT    NOT NULL,
    is_admin INTEGER NOT NULL DEFAULT 0,
    created  TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE api_keys (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id   INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    key_hash  TEXT    NOT NULL,
    name      TEXT    NOT NULL,
    created   TEXT    NOT NULL DEFAULT (datetime('now')),
    last_used TEXT
);

-- Persisted hardware inventory
CREATE TABLE devices (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    device_key TEXT    UNIQUE NOT NULL,  -- app identity derived from OS-queryable USB metadata
    usb_serial TEXT,                     -- raw USB serial, if the device exposes one
    name       TEXT,
    created    TEXT    NOT NULL DEFAULT (datetime('now'))
);

-- Arbitrary key-value tags for search and selection
CREATE TABLE device_tags (
    device_id INTEGER NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    key       TEXT    NOT NULL,
    value     TEXT    NOT NULL,
    PRIMARY KEY (device_id, key)
);
```

Notes:
- `device_key` is the persisted identity. Prefer `serial:<usb_serial>` when the USB device exposes a serial number. Otherwise fall back to a topology-derived key such as `topology:<hub_location>/<port_chain>`.
- `tty_path`, live USB path, and live hub devnode / port are not persisted. The `device` crate resolves `device_key -> current runtime attachment` on each scan.
- Topology-derived identities are less stable than USB serials. If a device without a USB serial number moves to a different hub / port, it may reappear as a new discovered device.
- Reservations are in-memory only (`DashMap<device_id, user_id>` in `AppState`). On server restart, all reservations are cleared.

## Device Lifecycle & USB Reconciliation

The database inventory and the set of physically connected USB devices
can diverge. A device can be in the DB but unplugged, or plugged in but
not yet registered. The server reconciles these two views.

### Device States

| State | In DB? | On USB? | Meaning |
|---|---|---|---|
| **online** | Yes | Yes | Registered and physically connected. Available for reservation. |
| **reserved** | Yes | Yes | Registered, connected, and held by a user. |
| **offline** | Yes | No | Registered but not currently detected. Cannot be reserved. Shown with an "offline" badge. |
| **unregistered** | No | Yes | An eligible USB serial device is detected, but its `device_key` is not in the DB. Shown in a separate "Discovered Devices" section for registration. |

### Reconciliation Logic

On startup and periodically (or via udev hotplug events), the
`DeviceManager` scans USB and the server reconciles:

1. **Scan USB**. `DeviceManager::scan()` returns a `HashMap<device_key, DeviceInfo>` of all currently connected eligible devices.
2. **Match against DB**. For each registered device:
   - If its `device_key` appears in the scan -> state is **online** (or **reserved** if held).
   - If its `device_key` is absent -> state is **offline**.
3. **Find unregistered**. Any `device_key` in the scan that has no matching DB row -> **unregistered** device, surfaced for registration.

This reconciliation result is held in `AppState` and refreshed on scan.
The API exposes it.

### Constraints

- **Cannot reserve an offline device.** The server rejects the attempt with a clear error ("Device is offline / not connected").
- **If a reserved device goes offline** (USB disconnect during use), the WebSocket (if open) receives `{"type": "status", "connected": false}` and UART I/O will error. The reservation is **not** automatically released. This avoids surprising the user if the disconnect is transient.
- **Registering an unregistered device** promotes it to **online** immediately if it is still present on USB.
- **Only eligible USB devices are surfaced.** If the host can see a tty but cannot confirm an ancestor hub with individually switchable port power, that attachment is ignored.

## API Design

### Authentication

Two auth mechanisms, checked in order via a tower middleware /
extractor:

1. **Session cookie**. For the web UI. Set on `POST /api/login`, HTTP-only cookie with a signed session token.
2. **Bearer token**. For API / SDK / CLI. `Authorization: Bearer <api_key>`.

There is **no public self-registration endpoint**. User accounts are
created by the bootstrap admin from the web UI only.

### REST Endpoints

All public endpoints return JSON. Web UI is served separately via maud
routes.

| Method | Path | Auth | Description |
|---|---|---|---|
| `POST` | `/api/login` | None | Login. Body: `{username, password}`. Sets session cookie. |
| `POST` | `/api/logout` | Yes | Clears session cookie. |
| `GET` | `/api/me` | Yes | Current user info. |
| `GET` | `/api/keys` | Yes | List your API keys (name, created, last_used; not the key value). |
| `POST` | `/api/keys` | Yes | Create API key. Body: `{name}`. Response includes the key once. |
| `DELETE` | `/api/keys/{id}` | Yes | Revoke an API key. |
| `GET` | `/api/devices` | Yes | List all registered devices with tags and state (`online`, `reserved`, `offline`). Supports tag filtering (`?tag.board=rp2040`) and state filtering (`?state=online`). |
| `GET` | `/api/devices/discovered` | Yes | List unregistered eligible USB devices (identity, USB metadata, tty path, USB path). |
| `POST` | `/api/devices` | Yes | Register a device. Body: `{device_key, name?, tags?}`. The `device_key` should usually come from the discovered-device list. |
| `PUT` | `/api/devices/{id}` | Yes | Update device name / tags. |
| `DELETE` | `/api/devices/{id}` | Yes | Remove a device from inventory. Must not be reserved. |
| `POST` | `/api/reserve` | Yes | Reserve a device. Body: `{device_id?}` or `{tags?}` (picks first available match). Returns reservation details. |
| `POST` | `/api/release/{device_id}` | Yes | Release your reservation on a device. |
| `GET` | `/api/reservations` | Yes | List all current reservations (all users visible). |
| `POST` | `/api/devices/{id}/power` | Yes | Power control. Body: `{action: "on"|"off"|"cycle"}`. Must hold reservation. |

### WebSocket Endpoint

| Path | Auth | Description |
|---|---|---|
| `WS /api/devices/{id}/connect` | Yes (via query param `?token=<api_key>` or session cookie) | Bidirectional UART stream. Must hold reservation. |

**WebSocket protocol:**
- **Binary frames**. Raw serial bytes, bidirectional. Client sends bytes -> forwarded to device TX. Device RX -> sent to client as binary frames.
- **Text frames**. JSON control messages:
  - Client -> Server: `{"type": "power", "action": "on"|"off"|"cycle"}`
  - Server -> Client: `{"type": "status", "connected": true|false}`, `{"type": "error", "message": "..."}`
- **Close**. Closing the WebSocket does not release the reservation.

## Server Startup & Bootstrap Admin

After config loading and DB migrations, the server runs
`ensure_bootstrap_admin()`.

- The bootstrap username is fixed as `admin`.
- If `admin` does not exist, create it with `is_admin = 1`.
- Password source precedence:
  1. `--admin-password` CLI flag
  2. `REMOTE_PI_ADMIN_PASSWORD` env var
  3. generated random password
- If the password is generated, log it once at startup with a clear message that it will not be shown again.
- If `admin` already exists, do not rotate the password automatically and do not emit a new random password.
- Additional users are created only from the admin web UI. There is no CLI, SDK, or public API flow for user creation.

## device Crate Design

### DeviceManager

Central struct that owns knowledge of all eligible serial-over-USB
devices.

```rust
pub struct DeviceManager {
    /// device_key -> DeviceInfo
    devices: DashMap<String, DeviceInfo>,
}

pub struct DeviceInfo {
    pub device_key: String,
    pub usb_serial: Option<String>,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub usb_path: String,       // e.g. "1-4.2"
    pub tty_path: PathBuf,      // e.g. "/dev/ttyUSB0" or "/dev/ttyACM0"
    pub hub_devnode: String,    // e.g. "/dev/bus/usb/001/002"
    pub hub_port: u16,          // downstream port on the controllable hub
}
```

**Key operations:**
- `scan() -> HashMap<String, DeviceInfo>`: walk `/sys/bus/usb/devices/`, find USB attachments that expose a serial tty and sit under a hub the OS reports as per-port power-switchable. Return all currently connected eligible devices keyed by `device_key`.
- `open_serial(device_key) -> AsyncSerial`: open the tty for a device at 115200 8N1 (or configurable baud).
- `power_control(device_key, action)`: use the ioctl-based hub power control.
- `is_connected(device_key) -> bool`: check if a device is currently on USB (fast lookup from cached scan).
- Optionally: udev monitor for hotplug events (future enhancement).

The `DeviceManager` caches the latest scan result. The `web` crate
calls `scan()` periodically (for example every 10 seconds) or on demand,
and reconciles against the DB to compute device states.

### Discovery Logic

1. Enumerate `/sys/bus/usb/devices/*/`.
2. For each USB device / interface, determine whether it resolves to a tty (`/dev/ttyUSB*`, `/dev/ttyACM*`, etc.). This is the USB serial capability requirement.
3. Read OS-queryable metadata such as USB serial number, manufacturer, product, bus path, and tty path.
4. Walk ancestor hubs and keep only devices whose ancestry includes a hub the OS confirms supports individually controlled port power.
5. Build `device_key` from the USB serial when present; otherwise fall back to a topology-derived key.

This allows CP210X, FTDI, CDC-ACM, CH34x, and similar USB serial devices
without baking vendor-specific assumptions into the core design.

### DeviceBackend Trait (for testing)

```rust
pub trait DeviceBackend: Send + Sync {
    fn scan(&self) -> Result<HashMap<String, DeviceInfo>>;
    fn open_serial(&self, device_key: &str) -> Result<Box<dyn AsyncReadWrite>>;
    fn power_control(&self, device_key: &str, action: PowerAction) -> Result<()>;
}
```

Real implementation walks sysfs + opens real ttys. Mock implementation
returns canned device lists and uses PTY pairs for serial I/O.

## Web UI Pages (maud + htmx + tailwind)

| Page | Route | Description |
|---|---|---|
| Login | `GET /` (unauthenticated) | Username / password form. |
| Dashboard | `GET /` (authenticated) | Device list grouped by state: online, reserved, offline. Tag filters and reserve button on online devices. |
| Discovered | `GET /discovered` | List of unregistered eligible USB devices with OS metadata. Each has a "Register" button that opens a form to set name + tags. |
| Device Console | `GET /device/{id}` | xterm.js terminal wired to the WebSocket. Power control buttons. Status indicator (connected / disconnected). |
| API Keys | `GET /keys` | List / create / revoke API keys. |
| Users | `GET /users` | Admin-only page for creating users through the UI. No public self-signup page. |

htmx handles:
- reserving / releasing devices without full page reload
- API key management (create / delete)
- device status polling (`hx-trigger="every 5s"`) to refresh state badges
- discovered-device list auto-refresh
- admin-only user creation from the Users page

## SDK Design (Rust)

```rust
pub struct Client {
    base_url: Url,
    api_key: String,
    http: reqwest::Client,
}

impl Client {
    pub fn new(base_url: &str, api_key: &str) -> Self;

    // Device management
    pub async fn list_devices(&self, tags: Option<&HashMap<String, String>>) -> Result<Vec<Device>>;

    // Reservations
    pub async fn reserve(&self, request: ReserveRequest) -> Result<Reservation>;
    pub async fn release(&self, device_id: i64) -> Result<()>;
    pub async fn reservations(&self) -> Result<Vec<Reservation>>;

    // Power
    pub async fn power(&self, device_id: i64, action: PowerAction) -> Result<()>;

    // Serial streaming
    pub async fn connect(&self, device_id: i64) -> Result<UartStream>;
}

pub struct UartStream { /* wraps tokio_tungstenite WebSocket */ }
impl UartStream {
    pub async fn read(&mut self) -> Result<Bytes>;
    pub async fn write(&mut self, data: &[u8]) -> Result<()>;
}
```

User-management APIs are intentionally omitted from the SDK because
account creation is a UI-only workflow.

## CLI Design (clap)

```text
remote-pi-cli [--server URL] [--key API_KEY]

Commands:
  list                     List all devices (shows tags, availability)
  reserve [--id ID] [--tag KEY=VALUE ...]
                           Reserve a device
  release <device_id>      Release reservation
  connect <device_id>      Open interactive serial console (raw terminal mode)
  power <device_id> <on|off|cycle>
                           Control device power
  keys list                List your API keys
  keys create <name>       Create a new API key
  keys revoke <id>         Revoke an API key
```

`connect` puts the terminal in raw mode and bridges stdin / stdout to
the WebSocket binary stream.

Config: `--server` and `--key` can also be set via
`REMOTE_PI_SERVER` and `REMOTE_PI_KEY` env vars, or a
`~/.config/remote-pi/config.toml`.

The server binary also supports bootstrap-admin configuration through
`--admin-password` or `REMOTE_PI_ADMIN_PASSWORD`.

## Python SDK

```python
class RemotePiClient:
    def __init__(self, base_url: str, api_key: str): ...
    def list_devices(self, tags: dict | None = None) -> list[Device]: ...
    def reserve(self, device_id: int | None = None, tags: dict | None = None) -> Reservation: ...
    def release(self, device_id: int) -> None: ...
    def power(self, device_id: int, action: str) -> None: ...
    def connect(self, device_id: int) -> UartStream: ...

class UartStream:
    def read(self) -> bytes: ...
    def write(self, data: bytes) -> None: ...
    # also async variants via aiohttp / websockets
```

Dependencies: `requests`, `websockets` (or `websocket-client`).

User-management APIs are intentionally omitted here as well.

## Testing Strategy

Tests are first-class and developed alongside (or before) the code they
exercise. Every phase below includes its test work.

### Test Infrastructure

```text
crates/
├── web/
│   └── tests/             # integration tests
│       ├── common/mod.rs  # TestApp helper: spins up axum on random port w/ in-memory SQLite
│       ├── auth.rs        # bootstrap admin login, logout, API key flows
│       ├── users.rs       # admin-only UI user creation
│       ├── devices.rs     # device CRUD + tag filtering + discovered devices
│       ├── reconcile.rs   # DB<->USB state reconciliation (online/offline/discovered)
│       ├── reserve.rs     # reservation lifecycle + offline rejection
│       └── connect.rs     # WebSocket serial + power control
├── device/
│   ├── src/mock.rs        # MockDeviceBackend (cfg(test)): canned scans, PTY serial, recorded power
│   └── tests/
│       ├── discovery.rs   # real scan() against a fake sysfs temp dir
│       └── power.rs       # ioctl struct construction (unit); real hardware (#[ignore])
├── sdk/
│   └── tests/
│       ├── client.rs      # against a real TestApp server (uses web's test infra)
│       └── stream.rs      # WebSocket stream integration
└── cli/
    └── tests/
        └── commands.rs    # subprocess invocations of the CLI binary against TestApp
python/
└── tests/
    ├── conftest.py        # pytest fixture: launch TestApp server
    ├── test_client.py     # all SDK methods
    └── test_stream.py     # WebSocket streaming
```

### Key Test Helpers

**`TestApp`** (in `web/tests/common/mod.rs`):
- Starts the full axum app on `127.0.0.1:0` (random port) with an in-memory SQLite DB.
- Bootstraps the `admin` user using a test password source.
- Provides helpers such as `login_admin()`, `create_api_key()`, `add_device()`, and `create_user_via_ui()` for fast test setup.
- Includes a **mock `DeviceBackend`** that simulates eligible device discovery and serial I/O without real hardware. The mock lets tests control which `device_key`s are "connected" to exercise reconciliation states.
- Tears down on drop.

**Mock sysfs** (in `device/tests/`):
- Creates a temp directory tree mimicking `/sys/bus/usb/devices/` with fake USB serial devices and ancestor hubs.
- Tests that the real `DeviceBackend` `scan()` correctly parses the tree, resolves tty and hub info, and rejects devices that lack a power-switchable hub ancestor.
- This is the only place that tests sysfs parsing. It must use the real discovery code against a fake filesystem.

**Mock `DeviceBackend`** (in `device/src/mock.rs`, `#[cfg(test)]`):
- Completely bypasses sysfs. `scan()` returns a canned `HashMap<device_key, DeviceInfo>` that tests configure.
- `open_serial()` returns a PTY pair wrapped in `AsyncReadWrite`.
- `power_control()` records calls for assertion.
- Used by all `web` integration tests (`TestApp`) and SDK tests.

### What Gets Tested

| Layer | Unit tests | Integration tests |
|---|---|---|
| `device::discovery` | Real `scan()` against a mock sysfs temp dir | -- |
| `device::power` | ioctl struct construction, error handling | Real hardware only (`#[ignore]`, manual) |
| `device::mock` | Mock backend: canned scan results, PTY-based serial, recorded power calls | Used transitively by all web / sdk / cli tests |
| `web::bootstrap` | Admin bootstrap password precedence, no-op when `admin` already exists | Bootstrap admin login flow |
| `web::auth` | Password hash / verify, API key generation | Login -> key create -> authed request flow |
| `web::routes::users` | Admin-only create-user validation | Admin can create a user through the UI; non-admin is rejected; no public register route |
| `web::routes::devices` | -- | CRUD lifecycle, tag filtering queries, state filtering (`?state=online`), discovered devices listing |
| `web::reconciliation` | -- | DB + USB reconciliation: device in DB + on USB -> online; device in DB + not on USB -> offline; device on USB + not in DB -> discovered |
| `web::routes::reserve` | -- | Reserve -> verify ownership -> release; double-reserve rejection; reserve-by-tags; reject reserve on offline device |
| `web::routes::connect` | -- | WS connect -> send binary -> receive echo (mock serial loopback); power control over text frames; auth rejection; connect to offline device rejected |
| `sdk` | -- | All client methods against TestApp; stream read / write |
| `cli` | -- | Subprocess: `list`, `reserve`, `connect` (with short timeout), `release` against TestApp |
| Python SDK | -- | pytest: all methods against TestApp |

### Testing Principles

- **No real hardware in CI.** All device interaction goes through a `DeviceBackend` trait so tests can use the mock. Hardware tests exist but are `#[ignore]` and run manually on the lab machine.
- **Integration tests hit the real HTTP stack.** No mocking axum internals. Tests boot the real server and make real HTTP / WS requests.
- **Tests document the contract.** Each endpoint has tests for success, auth failure, and key error cases.
- **Bootstrap auth is testable.** Random-password generation is injectable so tests can assert the bootstrap path without scraping logs.
- **Python tests use the same TestApp.** A pytest fixture starts the Rust server binary as a subprocess and tears it down after the test session.

## Implementation Order

### Phase 1: Foundation
1. Cargo workspace setup (root `Cargo.toml`, all 4 crate scaffolds)
2. `device` crate: define `DeviceBackend` trait, implement real backend (`discovery.rs`, `power.rs`, `serial.rs`) and mock backend
3. `device` tests: mock-sysfs discovery tests, PTY loopback serial tests, ioctl struct construction tests
4. `web` crate: `db.rs` with migrations, `auth.rs` with password hashing + API key logic, `config.rs` for bootstrap-admin settings
5. `web` crate: `bootstrap.rs` to ensure the `admin` user exists, plus `TestApp` with in-memory DB and mock `DeviceBackend`
6. `web` unit tests: password hash round-trip, bootstrap-admin password precedence, API key generation + validation

### Phase 2: Core Server
7. `web` crate: auth routes (login, logout, me, API keys)
8. Auth integration tests: bootstrap admin login, session vs bearer auth, rejection cases
9. `web` crate: admin-only user-management UI routes
10. User-management integration tests: admin create user, non-admin rejection, no public self-register route
11. `web` crate: device CRUD routes + reservation routes
12. Device + reservation integration tests: CRUD lifecycle, tag filtering, reserve / release / double-reserve, reserve-by-tags
13. `web` crate: WebSocket serial streaming (`connect.rs`) + power control route
14. WebSocket integration tests: connect -> binary echo via mock loopback, power control via text frames, auth + reservation enforcement

### Phase 3: Clients
15. `sdk` crate: HTTP client wrapping all public REST endpoints + WebSocket stream wrapper
16. SDK integration tests: all client methods against TestApp, stream read / write
17. `cli` crate: all commands using SDK
18. CLI integration tests: subprocess invocations of reserve / list / connect / release against TestApp
19. Python SDK: pure Python client
20. Python tests: pytest suite against TestApp subprocess

### Phase 4: UI
21. `web` crate: maud templates + tailwind + htmx for login, dashboard, discovered devices, users, API keys, and console pages
22. xterm.js integration for the device console page

### Phase 5: Polish
23. OpenAPI spec in `docs/api.yaml` for the public API surface
24. Error handling audit, logging (`tracing`), especially bootstrap-admin password logging
25. README / deployment docs, including first-start bootstrap instructions
26. CI setup: `cargo test` runs all non-`#[ignore]` tests, Python tests in a separate job

## Reference Code

### USB Hub Port Power Control

```rust
use nix::fcntl::{open, OFlag};
use nix::sys::stat::Mode;
use std::os::fd::AsRawFd;
use std::thread::sleep;
use std::time::Duration;

// Mirror the kernel's usbdevfs_ctrltransfer struct
#[repr(C)]
struct UsbCtrlTransfer {
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    length: u16,
    timeout: u32,
    data: *mut u8,
}

// USBDEVFS_CONTROL = _IOWR('U', 0, struct usbdevfs_ctrltransfer)
// On x86_64: direction=3 (RW), size=26, type='U'(0x55), nr=0
// = 0xC0185500
nix::ioctl_readwrite!(usbdevfs_control, b'U', 0, UsbCtrlTransfer);

const USB_REQ_SET_FEATURE: u8 = 0x03;
const USB_REQ_CLEAR_FEATURE: u8 = 0x01;
const USB_PORT_FEAT_POWER: u16 = 8;
const USB_RT_PORT: u8 = 0x23; // USB_DIR_OUT | USB_TYPE_CLASS | USB_RECIP_OTHER

fn hub_port_power(hub_devnode: &str, port: u16, on: bool) -> nix::Result<()> {
    let fd = open(hub_devnode, OFlag::O_RDWR, Mode::empty())?;

    let mut ctrl = UsbCtrlTransfer {
        request_type: USB_RT_PORT,
        request: if on { USB_REQ_SET_FEATURE } else { USB_REQ_CLEAR_FEATURE },
        value: USB_PORT_FEAT_POWER,
        index: port,
        length: 0,
        timeout: 5000,
        data: std::ptr::null_mut(),
    };

    unsafe { usbdevfs_control(fd.as_raw_fd(), &mut ctrl) }?;
    Ok(())
}

fn power_cycle(hub_devnode: &str, port: u16) -> nix::Result<()> {
    hub_port_power(hub_devnode, port, false)?;
    sleep(Duration::from_secs(2));
    hub_port_power(hub_devnode, port, true)?;
    Ok(())
}
```
