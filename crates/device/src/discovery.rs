use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use tracing::debug;

use crate::{power, DeviceInfo, Error, Result};

pub fn scan_sysfs(sysfs_root: &Path, dev_root: &Path) -> Result<HashMap<String, DeviceInfo>> {
    let mut devices = HashMap::new();
    let mut supported_hubs = HashMap::new();

    if !sysfs_root.exists() {
        return Ok(devices);
    }

    for entry in fs::read_dir(sysfs_root)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }

        let usb_path = match path.file_name().and_then(|value| value.to_str()) {
            Some(value) if is_usb_topology_path(value) => value.to_string(),
            _ => continue,
        };

        let tty_name = match find_first_tty(&path, &usb_path)? {
            Some(value) => value,
            None => continue,
        };

        let (hub_location, hub_devnode, hub_port) =
            match find_controllable_hub(sysfs_root, &usb_path, &mut supported_hubs)? {
                Some(value) => value,
                None => continue,
            };

        let usb_serial = read_optional_string(path.join("serial"))?;
        let manufacturer = read_optional_string(path.join("manufacturer"))?;
        let product = read_optional_string(path.join("product"))?;
        let device_key = build_device_key(&usb_path, usb_serial.as_deref());
        let tty_path = dev_root.join(tty_name);
        debug!(
            device_key = %device_key,
            usb_path = %usb_path,
            tty_path = %tty_path.display(),
            hub_location = %hub_location,
            hub_devnode = %hub_devnode,
            hub_port,
            "discovered controllable serial device"
        );

        devices.insert(
            device_key.clone(),
            DeviceInfo {
                device_key,
                usb_serial,
                manufacturer,
                product,
                usb_path,
                tty_path,
                hub_location,
                hub_devnode,
                hub_port,
            },
        );
    }

    Ok(devices)
}

fn find_first_tty(path: &Path, usb_path: &str) -> Result<Option<String>> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if !file_type.is_dir() {
            continue;
        }

        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| Error::Discovery("invalid interface path".to_string()))?;

        if let Some(tty_name) = tty_name_from_dir(&entry.path(), &name)? {
            return Ok(Some(tty_name));
        }

        if name.starts_with(&format!("{usb_path}:")) {
            if let Some(tty_name) = find_tty_in_interface(&entry.path())? {
                return Ok(Some(tty_name));
            }
        }
    }

    Ok(None)
}

fn find_tty_in_interface(path: &Path) -> Result<Option<String>> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if !file_type.is_dir() {
            continue;
        }

        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| Error::Discovery("invalid interface child path".to_string()))?;

        if let Some(tty_name) = tty_name_from_dir(&entry.path(), &name)? {
            return Ok(Some(tty_name));
        }

        if let Some(tty_name) = find_tty_one_level_down(&entry.path())? {
            return Ok(Some(tty_name));
        }
    }

    Ok(None)
}

fn find_tty_one_level_down(path: &Path) -> Result<Option<String>> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if !file_type.is_dir() {
            continue;
        }

        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| Error::Discovery("invalid nested tty path".to_string()))?;

        if let Some(tty_name) = tty_name_from_dir(&entry.path(), &name)? {
            return Ok(Some(tty_name));
        }
    }

    Ok(None)
}

fn tty_name_from_dir(path: &Path, name: &str) -> Result<Option<String>> {
    if is_tty_name(name) {
        return Ok(Some(name.to_string()));
    }

    if name == "tty" {
        return read_first_tty_entry(path);
    }

    Ok(None)
}

fn read_first_tty_entry(path: &Path) -> Result<Option<String>> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if !file_type.is_dir() {
            continue;
        }

        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| Error::Discovery("invalid tty path".to_string()))?;
        if is_tty_name(&name) {
            return Ok(Some(name));
        }
    }

    Ok(None)
}

fn find_controllable_hub(
    sysfs_root: &Path,
    usb_path: &str,
    supported_hubs: &mut HashMap<String, bool>,
) -> Result<Option<(String, String, u16)>> {
    let Some((hub_sysfs_path, hub_location, hub_port)) = immediate_parent_hub(usb_path)? else {
        return Ok(None);
    };

    let hub_dir = sysfs_root.join(&hub_sysfs_path);
    if !hub_dir.is_dir() {
        return Ok(None);
    }

    let Some(hub_devnode) = hub_devnode(&hub_dir)? else {
        return Ok(None);
    };

    let supported = match supported_hubs.get(&hub_location) {
        Some(supported) => *supported,
        None => {
            let supported = supports_per_port_power(&hub_dir, &hub_location)?;
            supported_hubs.insert(hub_location.clone(), supported);
            supported
        }
    };
    if !supported {
        return Ok(None);
    }

    Ok(Some((hub_location, hub_devnode, hub_port)))
}

fn immediate_parent_hub(usb_path: &str) -> Result<Option<(String, String, u16)>> {
    let Some((bus, ports)) = usb_path.split_once('-') else {
        return Ok(None);
    };

    let segments: Vec<&str> = ports.split('.').collect();
    let Some(port) = segments.last() else {
        return Ok(None);
    };
    let port = port
        .parse::<u16>()
        .map_err(|err| Error::Discovery(format!("invalid downstream port in {usb_path}: {err}")))?;

    let (hub_sysfs_path, hub_location) = if segments.len() == 1 {
        (format!("usb{bus}"), bus.to_string())
    } else {
        let location = format!("{bus}-{}", segments[..segments.len() - 1].join("."));
        (location.clone(), location)
    };

    Ok(Some((hub_sysfs_path, hub_location, port)))
}

fn supports_per_port_power(path: &Path, hub_location: &str) -> Result<bool> {
    if let Some(marker) = read_optional_string(path.join("power_switchable"))? {
        return Ok(matches!(marker.as_str(), "1" | "true" | "yes"));
    }

    match power::supports_per_port_power(hub_location) {
        Ok(value) => Ok(value),
        Err(err) => {
            debug!(
                hub_location,
                error = %err,
                "unable to verify uhubctl support for hub"
            );
            Ok(false)
        }
    }
}

fn hub_devnode(path: &Path) -> Result<Option<String>> {
    if let Some(value) = read_optional_string(path.join("hub_devnode"))? {
        return Ok(Some(value));
    }

    let busnum = read_optional_string(path.join("busnum"))?;
    let devnum = read_optional_string(path.join("devnum"))?;
    match (busnum, devnum) {
        (Some(busnum), Some(devnum)) => {
            let busnum = busnum.parse::<u16>().map_err(|err| {
                Error::Discovery(format!("invalid busnum in {}: {err}", path.display()))
            })?;
            let devnum = devnum.parse::<u16>().map_err(|err| {
                Error::Discovery(format!("invalid devnum in {}: {err}", path.display()))
            })?;
            Ok(Some(format!("/dev/bus/usb/{busnum:03}/{devnum:03}")))
        }
        _ => Ok(None),
    }
}

fn build_device_key(usb_path: &str, usb_serial: Option<&str>) -> String {
    match usb_serial {
        Some(serial) if !serial.is_empty() => format!("serial:{serial}"),
        _ => format!("topology:{usb_path}"),
    }
}

fn is_usb_topology_path(value: &str) -> bool {
    let Some((bus, ports)) = value.split_once('-') else {
        return false;
    };

    !bus.is_empty()
        && bus.chars().all(|char| char.is_ascii_digit())
        && !ports.is_empty()
        && ports
            .split('.')
            .all(|segment| !segment.is_empty() && segment.chars().all(|char| char.is_ascii_digit()))
}

fn is_tty_name(value: &str) -> bool {
    value.starts_with("ttyUSB") || value.starts_with("ttyACM") || value.starts_with("ttyAMA")
}

fn read_optional_string(path: PathBuf) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(value) => {
            let trimmed = value.trim().to_string();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed))
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}
