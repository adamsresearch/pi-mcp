use remote_pi_device::discovery::{
    join_devices, parse_uhubctl_output, SerialPortEntry, UhubctlPort, UsbDeviceId,
};
use remote_pi_device::UsbLocation;

#[test]
fn parses_single_hub_with_connected_device() {
    let output = "\
Current status for hub 1-6.4.2 [2109:2817 VIA Labs, Inc. USB2.0 Hub, USB 2.10, 4 ports, ppps]
  Port 1: 0100 power
  Port 2: 0100 power
  Port 3: 0103 power enable connect [10c4:ea60 Silicon Labs CP210x UART Bridge, USB 1.10, 0 ports]
  Port 4: 0100 power
";
    let ports = parse_uhubctl_output(output);
    assert_eq!(ports.len(), 4);

    let p3 = &ports[2];
    assert_eq!(p3.hub_location, UsbLocation::parse("1-6.4.2").unwrap());
    assert_eq!(p3.port, 3);
    assert_eq!(p3.device_id, Some(UsbDeviceId::new(0x10c4, 0xea60)));
    assert_eq!(p3.usb_serial, None);
    assert!(p3.connected);

    let p1 = &ports[0];
    assert!(!p1.connected);
    assert_eq!(p1.device_id, None);
    assert_eq!(p1.usb_serial, None);
}

#[test]
fn parses_multiple_hubs() {
    let output = "\
Current status for hub 1-6.4.2 [2109:2817 VIA Labs, Inc. USB2.0 Hub]
  Port 1: 0103 power enable connect [10c4:ea60 Silicon Labs CP210x]
Current status for hub 1-6.4.3 [2109:2817 VIA Labs, Inc. USB2.0 Hub]
  Port 2: 0103 power enable connect [10c4:ea60 Silicon Labs CP210x]
";
    let ports = parse_uhubctl_output(output);
    assert_eq!(ports.len(), 2);
    assert_eq!(
        ports[0].hub_location,
        UsbLocation::parse("1-6.4.2").unwrap()
    );
    assert_eq!(ports[0].port, 1);
    assert_eq!(ports[0].usb_serial, None);
    assert_eq!(
        ports[1].hub_location,
        UsbLocation::parse("1-6.4.3").unwrap()
    );
    assert_eq!(ports[1].port, 2);
    assert_eq!(ports[1].usb_serial, None);
}

#[test]
fn parses_port_without_device() {
    let output = "\
Current status for hub 1-6 [2109:2817 VIA Labs]
  Port 1: 0100 power
  Port 2: 0100 power
";
    let ports = parse_uhubctl_output(output);
    assert_eq!(ports.len(), 2);
    for p in &ports {
        assert!(!p.connected);
        assert_eq!(p.device_id, None);
        assert_eq!(p.usb_serial, None);
    }
}

#[test]
fn handles_empty_uhubctl_output() {
    let ports = parse_uhubctl_output("");
    assert!(ports.is_empty());
}

#[test]
fn parses_usb_serial_from_uhubctl_output() {
    let output = "\
Current status for hub 3-1 [2109:2817 VIA Labs, Inc. USB2.0 Hub]
  Port 2: 0103 power enable connect [10c4:ea60 Silicon Labs CP2102N USB to UART Bridge Controller 18834676c112f01186446a74801f8d56]
";
    let ports = parse_uhubctl_output(output);
    assert_eq!(ports.len(), 1);
    assert_eq!(
        ports[0].usb_serial.as_deref(),
        Some("18834676c112f01186446a74801f8d56")
    );
}

#[test]
fn joins_serial_and_uhubctl_by_device_id() {
    let id = UsbDeviceId::new(0x10c4, 0xea60);
    let uhubctl = vec![UhubctlPort {
        hub_location: UsbLocation::parse("1-6.4.2").unwrap(),
        port: 3,
        device_id: Some(id),
        usb_serial: None,
        connected: true,
    }];
    let serial = vec![SerialPortEntry {
        port_name: "/dev/ttyUSB0".to_string(),
        device_id: id,
        serial_number: Some("ABC123".to_string()),
        manufacturer: Some("Silicon Labs".to_string()),
        product: Some("CP2102".to_string()),
    }];

    let devices = join_devices(&uhubctl, &serial);
    assert_eq!(devices.len(), 1);

    let device = devices.get("serial:ABC123").unwrap();
    assert_eq!(device.usb_path, UsbLocation::parse("1-6.4.2.3").unwrap());
    assert_eq!(device.tty_path, std::path::PathBuf::from("/dev/ttyUSB0"));
    assert_eq!(device.manufacturer.as_deref(), Some("Silicon Labs"));
    assert_eq!(device.product.as_deref(), Some("CP2102"));

    let (hub, port) = device.usb_path.parent().unwrap();
    assert_eq!(hub, UsbLocation::parse("1-6.4.2").unwrap());
    assert_eq!(port, 3);
}

#[test]
fn falls_back_to_topology_key_without_serial() {
    let id = UsbDeviceId::new(0x1234, 0x5678);
    let uhubctl = vec![UhubctlPort {
        hub_location: UsbLocation::parse("1-7").unwrap(),
        port: 2,
        device_id: Some(id),
        usb_serial: None,
        connected: true,
    }];
    let serial = vec![SerialPortEntry {
        port_name: "/dev/ttyACM0".to_string(),
        device_id: id,
        serial_number: None,
        manufacturer: None,
        product: None,
    }];

    let devices = join_devices(&uhubctl, &serial);
    assert!(devices.contains_key("topology:1-7.2"));
}

#[test]
fn skips_unmatched_serial_ports() {
    let uhubctl = vec![UhubctlPort {
        hub_location: UsbLocation::parse("1-6").unwrap(),
        port: 1,
        device_id: Some(UsbDeviceId::new(0xAAAA, 0xBBBB)),
        usb_serial: None,
        connected: true,
    }];
    let serial = vec![SerialPortEntry {
        port_name: "/dev/ttyUSB0".to_string(),
        device_id: UsbDeviceId::new(0xCCCC, 0xDDDD),
        serial_number: None,
        manufacturer: None,
        product: None,
    }];

    let devices = join_devices(&uhubctl, &serial);
    assert!(devices.is_empty());
}

#[test]
fn skips_disconnected_uhubctl_ports() {
    let id = UsbDeviceId::new(0x10c4, 0xea60);
    let uhubctl = vec![UhubctlPort {
        hub_location: UsbLocation::parse("1-6").unwrap(),
        port: 1,
        device_id: Some(id),
        usb_serial: None,
        connected: false,
    }];
    let serial = vec![SerialPortEntry {
        port_name: "/dev/ttyUSB0".to_string(),
        device_id: id,
        serial_number: Some("S1".to_string()),
        manufacturer: None,
        product: None,
    }];

    let devices = join_devices(&uhubctl, &serial);
    assert!(devices.is_empty());
}

#[test]
fn joins_identical_adapters_by_usb_serial() {
    let id = UsbDeviceId::new(0x10c4, 0xea60);
    let uhubctl = vec![
        UhubctlPort {
            hub_location: UsbLocation::parse("3-1").unwrap(),
            port: 1,
            device_id: Some(id),
            usb_serial: Some("gamma".to_string()),
            connected: true,
        },
        UhubctlPort {
            hub_location: UsbLocation::parse("3-1").unwrap(),
            port: 2,
            device_id: Some(id),
            usb_serial: Some("alpha".to_string()),
            connected: true,
        },
    ];
    let serial = vec![
        SerialPortEntry {
            port_name: "/dev/ttyUSB1".to_string(),
            device_id: id,
            serial_number: Some("alpha".to_string()),
            manufacturer: None,
            product: None,
        },
        SerialPortEntry {
            port_name: "/dev/ttyUSB0".to_string(),
            device_id: id,
            serial_number: Some("gamma".to_string()),
            manufacturer: None,
            product: None,
        },
    ];

    let devices = join_devices(&uhubctl, &serial);
    assert_eq!(
        devices.get("serial:alpha").unwrap().usb_path,
        UsbLocation::parse("3-1.2").unwrap()
    );
    assert_eq!(
        devices.get("serial:gamma").unwrap().usb_path,
        UsbLocation::parse("3-1.1").unwrap()
    );
}

#[test]
fn skips_ambiguous_identical_adapters_without_serial_numbers() {
    let id = UsbDeviceId::new(0x10c4, 0xea60);
    let uhubctl = vec![
        UhubctlPort {
            hub_location: UsbLocation::parse("3-1").unwrap(),
            port: 1,
            device_id: Some(id),
            usb_serial: None,
            connected: true,
        },
        UhubctlPort {
            hub_location: UsbLocation::parse("3-1").unwrap(),
            port: 2,
            device_id: Some(id),
            usb_serial: None,
            connected: true,
        },
    ];
    let serial = vec![SerialPortEntry {
        port_name: "/dev/ttyUSB0".to_string(),
        device_id: id,
        serial_number: Some("alpha".to_string()),
        manufacturer: None,
        product: None,
    }];

    let devices = join_devices(&uhubctl, &serial);
    assert!(devices.is_empty());
}
