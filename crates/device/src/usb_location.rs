use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// A parsed USB topology location, e.g. `1-6.4.2.3` (bus 1, ports [6,4,2,3]).
///
/// Encodes a position in the USB bus hierarchy. A root hub is just a bus
/// number with no ports (e.g. `1`). Each additional port segment represents
/// a hop through a hub.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UsbLocation {
    bus: u16,
    ports: Vec<u16>,
}

impl UsbLocation {
    /// Construct from already-validated components.
    pub fn new(bus: u16, ports: Vec<u16>) -> Self {
        Self { bus, ports }
    }

    /// Parse a USB topology string like `"1-6.4.2"` or `"1"` (root hub).
    pub fn parse(s: &str) -> Option<Self> {
        if let Some((bus_str, port_str)) = s.split_once('-') {
            let bus = bus_str.parse().ok()?;
            let ports = port_str
                .split('.')
                .map(|seg| seg.parse().ok())
                .collect::<Option<Vec<u16>>>()?;
            if ports.is_empty() {
                return None;
            }
            Some(Self { bus, ports })
        } else {
            // Root hub: just a bus number like "1"
            let bus = s.parse().ok()?;
            Some(Self {
                bus,
                ports: Vec::new(),
            })
        }
    }

    /// Return a new location with an additional port appended.
    pub fn child(&self, port: u16) -> Self {
        let mut ports = self.ports.clone();
        ports.push(port);
        Self {
            bus: self.bus,
            ports,
        }
    }

    /// Split into the parent hub location and the port number on that hub.
    /// Returns `None` for a root hub (no ports).
    pub fn parent(&self) -> Option<(Self, u16)> {
        let (&port, parent_ports) = self.ports.split_last()?;
        Some((
            Self {
                bus: self.bus,
                ports: parent_ports.to_vec(),
            },
            port,
        ))
    }

    pub fn bus(&self) -> u16 {
        self.bus
    }

    pub fn port_chain(&self) -> &[u16] {
        &self.ports
    }
}

impl fmt::Display for UsbLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ports.is_empty() {
            write!(f, "{}", self.bus)
        } else {
            write!(f, "{}-{}", self.bus, self.ports[0])?;
            for port in &self.ports[1..] {
                write!(f, ".{port}")?;
            }
            Ok(())
        }
    }
}

impl FromStr for UsbLocation {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s).ok_or(())
    }
}

impl Serialize for UsbLocation {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for UsbLocation {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::parse(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("invalid USB location: {s}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hub_with_ports() {
        let loc = UsbLocation::parse("1-6.4.2").unwrap();
        assert_eq!(loc.bus(), 1);
        assert_eq!(loc.port_chain(), &[6, 4, 2]);
    }

    #[test]
    fn parse_single_port() {
        let loc = UsbLocation::parse("1-7").unwrap();
        assert_eq!(loc.bus(), 1);
        assert_eq!(loc.port_chain(), &[7]);
    }

    #[test]
    fn parse_root_hub() {
        let loc = UsbLocation::parse("1").unwrap();
        assert_eq!(loc.bus(), 1);
        assert!(loc.port_chain().is_empty());
    }

    #[test]
    fn rejects_empty() {
        assert!(UsbLocation::parse("").is_none());
    }

    #[test]
    fn rejects_trailing_dash() {
        assert!(UsbLocation::parse("1-").is_none());
    }

    #[test]
    fn rejects_non_numeric() {
        assert!(UsbLocation::parse("abc").is_none());
        assert!(UsbLocation::parse("1-abc").is_none());
    }

    #[test]
    fn display_roundtrips() {
        for s in ["1", "1-7", "1-6.4.2", "2-1.2.3.4"] {
            let loc = UsbLocation::parse(s).unwrap();
            assert_eq!(loc.to_string(), s);
        }
    }

    #[test]
    fn child_appends_port() {
        let hub = UsbLocation::parse("1-6.4").unwrap();
        let device = hub.child(3);
        assert_eq!(device.to_string(), "1-6.4.3");
    }

    #[test]
    fn parent_strips_last_port() {
        let device = UsbLocation::parse("1-6.4.2.3").unwrap();
        let (hub, port) = device.parent().unwrap();
        assert_eq!(hub.to_string(), "1-6.4.2");
        assert_eq!(port, 3);
    }

    #[test]
    fn parent_of_single_port_is_root() {
        let device = UsbLocation::parse("1-7").unwrap();
        let (hub, port) = device.parent().unwrap();
        assert_eq!(hub.to_string(), "1");
        assert_eq!(port, 7);
    }

    #[test]
    fn parent_of_root_is_none() {
        let root = UsbLocation::parse("1").unwrap();
        assert!(root.parent().is_none());
    }

    #[test]
    fn serde_roundtrip() {
        let loc = UsbLocation::parse("1-6.4.2").unwrap();
        let json = serde_json::to_string(&loc).unwrap();
        assert_eq!(json, "\"1-6.4.2\"");
        let back: UsbLocation = serde_json::from_str(&json).unwrap();
        assert_eq!(back, loc);
    }

    #[test]
    fn hash_equality() {
        use std::collections::HashSet;
        let a = UsbLocation::parse("1-6.4.2").unwrap();
        let b = UsbLocation::new(1, vec![6, 4, 2]);
        let mut set = HashSet::new();
        set.insert(a.clone());
        assert!(set.contains(&b));
    }
}
