# Cross-Platform Device Discovery Refactor

## Context

Device discovery currently walks Linux sysfs (`/sys/bus/usb/devices`), making the entire system Linux-only. We're replacing this with a cross-platform approach: parse `uhubctl` output for hub/port/power info, use `serialport::available_ports()` for serial port enumeration, and join on VID:PID. This also involves conditional compilation for the Linux-only udev setup module.

## Strategy

1. **uhubctl** → enumerate power-controllable hubs, ports, and connected device VID:PID
2. **`tokio_serial::available_ports()`** (re-exported from serialport, cross-platform) → enumerate serial ports with USB metadata (path, VID, PID, serial_number, manufacturer, product)
3. **Join on VID:PID** (+ serial_number to disambiguate) → produce `DeviceInfo`

This eliminates sysfs, `/dev/bus/usb` path construction, and Linux tty naming (`ttyUSB*` etc.).

---

## Part 1: Rewrite `crates/device/src/discovery.rs`

Replace the entire 312-line sysfs scanner with three components:

### 1a. uhubctl output parser

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UhubctlPort {
    pub hub_location: String,      // "1-6.4.2.3"
    pub port: u16,                 // 3
    pub vid: Option<u16>,          // 0x10c4
    pub pid: Option<u16>,          // 0xea60
    pub connected: bool,
}

/// Parse raw uhubctl stdout into port entries.
pub fn parse_uhubctl_output(output: &str) -> Vec<UhubctlPort>
```

Parsing rules from uhubctl output format:
```
Current status for hub 1-6.4.2.3 [2109:2817 VIA Labs, ...]
  Port 1: 0100 power
  Port 3: 0103 power enable connect [10c4:ea60 Silicon Labs ...]
```
- Hub header: regex `Current status for hub (\S+)` → sets current hub_location
- Port line: regex `Port (\d+): \S+ (.*)` → extract port number, check for "connect", parse `[vid:pid ...]` if present

### 1b. Serial port enumeration wrapper

```rust
#[derive(Debug, Clone)]
pub struct SerialPortEntry {
    pub port_name: String,
    pub vid: u16,
    pub pid: u16,
    pub serial_number: Option<String>,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
}

pub fn enumerate_serial_ports() -> Result<Vec<SerialPortEntry>>
```

Calls `tokio_serial::available_ports()`, filters for `UsbPort` variant, maps fields.

### 1c. Join + top-level discovery

```rust
/// Pure function: join uhubctl and serial data into DeviceInfo map.
pub fn join_devices(
    uhubctl_ports: &[UhubctlPort],
    serial_ports: &[SerialPortEntry],
) -> HashMap<String, DeviceInfo>

/// Run uhubctl + enumerate serial ports + join.
pub fn discover_devices() -> Result<HashMap<String, DeviceInfo>>
```

Join algorithm:
- For each serial port, find uhubctl port(s) matching VID:PID
- Single match → pair directly
- Multiple matches → disambiguate by serial_number if available, else pair in sorted order
- No match → skip (not power-controllable)

`usb_path` constructed as `hub_location.port` (e.g., `1-6.4.2.3.3` for hub `1-6.4.2.3` port 3, or `1-7` for root hub `1` port 7).

If uhubctl is not installed or fails, `discover_devices` returns empty `HashMap` (no crash).

### 1d. Keep `build_device_key` (unchanged logic)

```rust
fn build_device_key(usb_path: &str, usb_serial: Option<&str>) -> String
```

---

## Part 2: Update `DeviceInfo` and `SystemDeviceBackend`

**`crates/device/src/lib.rs`**

- Change `hub_devnode: String` → `hub_devnode: Option<String>` (only used for logging, no longer derivable without sysfs)
- Remove `sysfs_root` and `dev_root` fields from `SystemDeviceBackend`
- Remove `SystemDeviceBackend::new()` constructor (no longer parameterized)
- Simplify `Default` to a unit-like struct
- Update `current_devices()` to call `discovery::discover_devices()`
- Update `log_power_target` debug format to handle `Option<String>`

Consumers that construct `DeviceInfo` directly:
- `crates/web/src/test_support.rs:148` → `hub_devnode: Some("...".into())`
- `crates/web/src/bin/test_server.rs:39` → same
- `crates/sdk/tests/bootloader.rs` → uses mock, no direct DeviceInfo construction

---

## Part 3: Remove `nix` dependency

- `crates/device/Cargo.toml` → remove `nix.workspace = true`
- `Cargo.toml` (workspace) → remove `nix` from `[workspace.dependencies]`

No code uses it — purely unused.

---

## Part 4: Conditional compilation for setup

**`crates/web/src/setup.rs`**

Keep `SetupArgs` unconditional (CLI parsing needs it on all platforms). Gate the implementation:

```rust
pub fn run_setup(args: SetupArgs) -> Result<(), Box<dyn std::error::Error>> {
    run_setup_impl(args)
}

#[cfg(target_os = "linux")]
fn run_setup_impl(args: SetupArgs) -> Result<(), Box<dyn std::error::Error>> {
    // existing udev logic
}

#[cfg(not(target_os = "linux"))]
fn run_setup_impl(_args: SetupArgs) -> Result<(), Box<dyn std::error::Error>> {
    Err("the setup command is only available on Linux (requires udev)".into())
}
```

Gate the helpers, constant, and tests with `#[cfg(target_os = "linux")]`.

---

## Part 5: Rewrite discovery tests

**`crates/device/tests/discovery.rs`** — replace all sysfs mock tests with:

- `parses_single_hub_with_connected_device` — canned uhubctl output
- `parses_multiple_hubs` — multi-hub output
- `parses_port_without_device` — disconnected port
- `handles_empty_uhubctl_output`
- `joins_serial_and_uhubctl_by_vid_pid` — happy path
- `disambiguates_by_serial_number` — two identical VID:PID
- `skips_unmatched_serial_ports` — serial port with no uhubctl counterpart

No longer needs `tempfile` dev-dependency for sysfs trees.

---

## Files Modified

| File | Change |
|------|--------|
| `crates/device/src/discovery.rs` | Complete rewrite |
| `crates/device/src/lib.rs` | `hub_devnode` → Option, simplify SystemDeviceBackend |
| `crates/device/tests/discovery.rs` | Complete rewrite |
| `crates/device/Cargo.toml` | Remove `nix` |
| `crates/web/src/setup.rs` | `#[cfg(target_os = "linux")]` gating |
| `crates/web/src/test_support.rs` | `hub_devnode: Some(...)` |
| `crates/web/src/bin/test_server.rs` | `hub_devnode: Some(...)` |
| `Cargo.toml` | Remove `nix` from workspace deps |

## Verification

- `cargo check --workspace` compiles
- `cargo test --workspace` — all tests pass
- `cargo check --target aarch64-apple-darwin` (cross-check macOS compilation, if rustup target available)
