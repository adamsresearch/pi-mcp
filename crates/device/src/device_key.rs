use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::UsbLocation;

/// A device identity key: either a USB serial number or a topology path.
///
/// Serializes as `"serial:{serial}"` or `"topology:{usb_path}"`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DeviceKey {
    Serial(String),
    Topology(UsbLocation),
}

impl DeviceKey {
    /// Parse a device key string like `"serial:ABC123"` or `"topology:1-6.4.2.3"`.
    pub fn parse(s: &str) -> Option<Self> {
        if let Some(serial) = s.strip_prefix("serial:") {
            if serial.is_empty() {
                return None;
            }
            Some(Self::Serial(serial.to_string()))
        } else if let Some(path) = s.strip_prefix("topology:") {
            UsbLocation::parse(path).map(Self::Topology)
        } else {
            None
        }
    }

    /// Build from discovery data: prefer serial key, fall back to topology.
    pub fn from_discovery(usb_path: &UsbLocation, usb_serial: Option<&str>) -> Self {
        match usb_serial {
            Some(serial) if !serial.is_empty() => Self::Serial(serial.to_string()),
            _ => Self::Topology(usb_path.clone()),
        }
    }

    /// Return the serial number if this is a serial-based key.
    pub fn serial(&self) -> Option<&str> {
        match self {
            Self::Serial(s) => Some(s),
            Self::Topology(_) => None,
        }
    }
}

impl fmt::Display for DeviceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Serial(serial) => write!(f, "serial:{serial}"),
            Self::Topology(path) => write!(f, "topology:{path}"),
        }
    }
}

impl FromStr for DeviceKey {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s).ok_or(())
    }
}

impl Serialize for DeviceKey {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for DeviceKey {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("invalid device key: {s}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_serial_key() {
        let dk = DeviceKey::parse("serial:ABC123").unwrap();
        assert_eq!(dk, DeviceKey::Serial("ABC123".into()));
        assert_eq!(dk.serial(), Some("ABC123"));
    }

    #[test]
    fn parse_topology_key() {
        let dk = DeviceKey::parse("topology:1-6.4.2.3").unwrap();
        assert_eq!(
            dk,
            DeviceKey::Topology(UsbLocation::parse("1-6.4.2.3").unwrap())
        );
        assert_eq!(dk.serial(), None);
    }

    #[test]
    fn rejects_empty_serial() {
        assert!(DeviceKey::parse("serial:").is_none());
    }

    #[test]
    fn rejects_unknown_prefix() {
        assert!(DeviceKey::parse("unknown:foo").is_none());
    }

    #[test]
    fn display_roundtrips() {
        for s in ["serial:ABC123", "topology:1-6.4.2.3"] {
            let dk = DeviceKey::parse(s).unwrap();
            assert_eq!(dk.to_string(), s);
        }
    }

    #[test]
    fn from_discovery_prefers_serial() {
        let path = UsbLocation::parse("1-6.4.2.3").unwrap();
        let dk = DeviceKey::from_discovery(&path, Some("ABC"));
        assert_eq!(dk, DeviceKey::Serial("ABC".into()));
    }

    #[test]
    fn from_discovery_falls_back_to_topology() {
        let path = UsbLocation::parse("1-6.4.2.3").unwrap();
        let dk = DeviceKey::from_discovery(&path, None);
        assert_eq!(dk, DeviceKey::Topology(path));
    }

    #[test]
    fn serde_roundtrip() {
        let dk = DeviceKey::Serial("ABC123".into());
        let json = serde_json::to_string(&dk).unwrap();
        assert_eq!(json, "\"serial:ABC123\"");
        let back: DeviceKey = serde_json::from_str(&json).unwrap();
        assert_eq!(back, dk);
    }
}
