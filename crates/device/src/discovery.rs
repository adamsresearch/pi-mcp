use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::process::Command;

use tracing::{debug, warn};

use crate::{DeviceInfo, DeviceKey, Result, UsbLocation};

// ---------------------------------------------------------------------------
// USB device identity (VID:PID pair)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UsbDeviceId {
    pub vid: u16,
    pub pid: u16,
}

impl UsbDeviceId {
    pub fn new(vid: u16, pid: u16) -> Self {
        Self { vid, pid }
    }

    /// Parse from a bracket-delimited string like `[10c4:ea60 Silicon Labs ...]`.
    fn parse_bracket(s: &str) -> Option<Self> {
        let s = s.trim_start_matches('[');
        let token = s.split_whitespace().next()?;
        let (vid_str, pid_str) = token.split_once(':')?;
        let vid = u16::from_str_radix(vid_str, 16).ok()?;
        let pid = u16::from_str_radix(pid_str.trim_end_matches(']'), 16).ok()?;
        Some(Self { vid, pid })
    }
}

impl fmt::Display for UsbDeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04x}:{:04x}", self.vid, self.pid)
    }
}

// ---------------------------------------------------------------------------
// uhubctl output parser
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UhubctlPort {
    pub hub_location: UsbLocation,
    pub port: u16,
    pub device_id: Option<UsbDeviceId>,
    pub usb_serial: Option<String>,
    pub connected: bool,
}

/// Parse raw `uhubctl` stdout into port entries.
pub fn parse_uhubctl_output(output: &str) -> Vec<UhubctlPort> {
    let mut ports = Vec::new();
    let mut current_hub: Option<UsbLocation> = None;

    for line in output.lines() {
        // Hub header: "Current status for hub 1-6.4.2.3 [2109:2817 ..."
        if let Some(rest) = line.strip_prefix("Current status for hub ") {
            if let Some(location_str) = rest.split_whitespace().next() {
                if let Some(location) = UsbLocation::parse(location_str) {
                    current_hub = Some(location);
                }
            }
            continue;
        }

        // Port line: "  Port 3: 0103 power enable connect [10c4:ea60 ...]"
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("Port ") {
            let Some(hub) = current_hub.as_ref() else {
                continue;
            };

            let Some((port_str, remainder)) = rest.split_once(':') else {
                continue;
            };
            let Ok(port) = port_str.trim().parse::<u16>() else {
                continue;
            };

            let connected = remainder.contains("connect");

            let device_id = remainder
                .find('[')
                .and_then(|i| UsbDeviceId::parse_bracket(&remainder[i..]));
            let usb_serial = remainder
                .find('[')
                .and_then(|i| parse_usb_serial_bracket(&remainder[i..]));

            ports.push(UhubctlPort {
                hub_location: hub.clone(),
                port,
                device_id,
                usb_serial,
                connected,
            });
        }
    }

    ports
}

// ---------------------------------------------------------------------------
// Serial port enumeration wrapper
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct SerialPortEntry {
    pub port_name: String,
    pub device_id: UsbDeviceId,
    pub serial_number: Option<String>,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
}

pub fn enumerate_serial_ports() -> Result<Vec<SerialPortEntry>> {
    let raw = tokio_serial::available_ports().map_err(crate::Error::Serial)?;
    let mut entries = Vec::new();
    for port in raw {
        if let tokio_serial::SerialPortType::UsbPort(usb) = port.port_type {
            entries.push(SerialPortEntry {
                port_name: port.port_name,
                device_id: UsbDeviceId::new(usb.vid, usb.pid),
                serial_number: usb.serial_number,
                manufacturer: usb.manufacturer,
                product: usb.product,
            });
        }
    }
    Ok(entries)
}

fn parse_usb_serial_bracket(s: &str) -> Option<String> {
    let token = s
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split_whitespace()
        .last()?;
    looks_like_usb_serial(token).then(|| token.to_string())
}

fn looks_like_usb_serial(token: &str) -> bool {
    token.len() >= 8
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && token.chars().any(|c| c.is_ascii_digit())
}

// ---------------------------------------------------------------------------
// Join + top-level discovery
// ---------------------------------------------------------------------------

/// Pure function: join uhubctl and serial data into a DeviceInfo map.
pub fn join_devices(
    uhubctl_ports: &[UhubctlPort],
    serial_ports: &[SerialPortEntry],
) -> HashMap<String, DeviceInfo> {
    let mut devices = HashMap::new();

    for sp in serial_ports {
        let candidates: Vec<&UhubctlPort> = uhubctl_ports
            .iter()
            .filter(|up| up.connected && up.device_id == Some(sp.device_id))
            .collect();

        let serial_matches: Vec<&UhubctlPort> = sp
            .serial_number
            .as_deref()
            .map(|serial_number| {
                candidates
                    .iter()
                    .copied()
                    .filter(|up| up.usb_serial.as_deref() == Some(serial_number))
                    .collect()
            })
            .unwrap_or_default();

        let matched = match serial_matches.as_slice() {
            [matched] => *matched,
            [] => match candidates.as_slice() {
                [] => continue,
                [matched] if matched.usb_serial.is_none() => *matched,
                [matched] if sp.serial_number.is_none() => *matched,
                [matched] => {
                    warn!(
                        tty_path = %sp.port_name,
                        device_id = %sp.device_id,
                        serial_number = ?sp.serial_number,
                        uhubctl_serial = ?matched.usb_serial,
                        hub_location = %matched.hub_location,
                        hub_port = matched.port,
                        "serial number mismatch between serial port metadata and uhubctl; skipping device"
                    );
                    continue;
                }
                _ => {
                    warn!(
                        tty_path = %sp.port_name,
                        device_id = %sp.device_id,
                        serial_number = ?sp.serial_number,
                        candidate_count = candidates.len(),
                        "ambiguous uhubctl matches for serial port; skipping device"
                    );
                    continue;
                }
            },
            _ => {
                warn!(
                    tty_path = %sp.port_name,
                    device_id = %sp.device_id,
                    serial_number = ?sp.serial_number,
                    candidate_count = serial_matches.len(),
                    "multiple uhubctl ports reported the same USB serial; skipping device"
                );
                continue;
            }
        };

        let usb_path = matched.hub_location.child(matched.port);
        let device_key = DeviceKey::from_discovery(&usb_path, sp.serial_number.as_deref());

        debug!(
            device_key = %device_key,
            usb_path = %usb_path,
            tty_path = %sp.port_name,
            hub_location = %matched.hub_location,
            hub_port = matched.port,
            "discovered controllable serial device"
        );

        devices.insert(
            device_key.to_string(),
            DeviceInfo {
                device_key,
                usb_serial: sp.serial_number.clone(),
                manufacturer: sp.manufacturer.clone(),
                product: sp.product.clone(),
                usb_path,
                tty_path: PathBuf::from(&sp.port_name),
            },
        );
    }

    devices
}

/// Run uhubctl, enumerate serial ports, and join the results.
pub fn discover_devices() -> Result<HashMap<String, DeviceInfo>> {
    let uhubctl_output = match Command::new("uhubctl").output() {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).into_owned()
        }
        Ok(output) => {
            debug!(
                status = ?output.status,
                stderr = %String::from_utf8_lossy(&output.stderr),
                "uhubctl exited with non-zero status"
            );
            return Ok(HashMap::new());
        }
        Err(err) => {
            debug!(error = %err, "uhubctl not available");
            return Ok(HashMap::new());
        }
    };

    let uhubctl_ports = parse_uhubctl_output(&uhubctl_output);
    let serial_ports = enumerate_serial_ports()?;
    Ok(join_devices(&uhubctl_ports, &serial_ports))
}
