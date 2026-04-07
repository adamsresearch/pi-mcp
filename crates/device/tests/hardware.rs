//! Hardware integration tests — require a real Pi running an echo kernel.
//!
//! Set `REMOTE_PI_TEST_SERIAL` to the USB serial number of the device under test.
//! Skipped automatically when the env var is absent.
//!
//! ```sh
//! REMOTE_PI_TEST_SERIAL=ABC123 cargo test -p remote-pi-device -- hardware
//! ```

use std::time::{Duration, Instant};

use remote_pi_device::discovery::discover_devices;
use remote_pi_device::power::{self, POWER_CYCLE_DELAY};
use remote_pi_device::serial;
use remote_pi_device::{DeviceInfo, PowerAction, UartConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn required_serial() -> Option<String> {
    std::env::var("REMOTE_PI_TEST_SERIAL").ok()
}

fn find_device_by_serial(serial: &str) -> Option<DeviceInfo> {
    let devices = discover_devices().expect("discover_devices failed");
    devices
        .into_values()
        .find(|d| d.usb_serial.as_deref() == Some(serial))
}

/// Wait for a device with the given serial to appear in discovery.
/// Returns the device or panics after the deadline.
fn wait_for_device(serial: &str, timeout: Duration) -> DeviceInfo {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(device) = find_device_by_serial(serial) {
            return device;
        }
        if Instant::now() > deadline {
            panic!("device with serial {serial} did not appear within {timeout:?}");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

async fn assert_echo(device: &DeviceInfo, payload: &[u8]) {
    let config = UartConfig::default();
    let mut port =
        serial::open_serial(&device.tty_path, &config).expect("failed to open serial port");

    port.write_all(payload).await.expect("serial write failed");

    let mut buf = vec![0u8; payload.len()];
    tokio::time::timeout(Duration::from_secs(2), port.read_exact(&mut buf))
        .await
        .expect("echo timed out")
        .expect("serial read failed");

    assert_eq!(buf, payload, "echoed bytes should match");
}

#[tokio::test]
async fn hardware_discover_echo_and_power_cycle() {
    let Some(serial) = required_serial() else {
        eprintln!("skipping: set REMOTE_PI_TEST_SERIAL to run hardware tests");
        return;
    };

    // -- discover --
    let device = find_device_by_serial(&serial)
        .unwrap_or_else(|| panic!("device with serial {serial} not found — is it plugged in?"));

    assert!(
        device.tty_path.exists(),
        "tty path {:?} should exist",
        device.tty_path
    );
    assert!(
        !device.usb_path.port_chain().is_empty(),
        "device should be behind at least one hub port"
    );

    // -- echo --
    assert_echo(&device, b"hardware test ping\n").await;

    // -- power cycle --
    let (hub, hub_port) = device
        .usb_path
        .parent()
        .expect("device must have a parent hub");

    power::power_control(&hub, hub_port, PowerAction::Cycle).expect("power cycle failed");

    // Wait for USB re-enumeration (cycle delay + re-enumeration headroom).
    let device =
        wait_for_device(&serial, POWER_CYCLE_DELAY + Duration::from_secs(10));

    // -- echo after power cycle --
    assert_echo(&device, b"post-cycle ping\n").await;
}
