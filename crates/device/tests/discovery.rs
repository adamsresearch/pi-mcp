use std::fs;

use remote_pi_device::discovery::scan_sysfs;
use tempfile::tempdir;

fn write_file(path: &std::path::Path, value: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, value).unwrap();
}

#[test]
fn discovers_serial_devices_under_controllable_hubs() {
    let temp = tempdir().unwrap();
    let sysfs = temp.path().join("sys");
    let dev = temp.path().join("dev");

    fs::create_dir_all(&dev).unwrap();

    write_file(&sysfs.join("1-4/power_switchable"), "1");
    write_file(&sysfs.join("1-4/busnum"), "1");
    write_file(&sysfs.join("1-4/devnum"), "2");

    write_file(&sysfs.join("1-4.2/serial"), "ABC123");
    write_file(&sysfs.join("1-4.2/manufacturer"), "Acme");
    write_file(&sysfs.join("1-4.2/product"), "Board");
    fs::create_dir_all(sysfs.join("1-4.2/tty/ttyUSB0")).unwrap();

    write_file(&sysfs.join("1-7/serial"), "NOHUB");
    fs::create_dir_all(sysfs.join("1-7/tty/ttyUSB1")).unwrap();

    let devices = scan_sysfs(&sysfs, &dev).unwrap();
    assert_eq!(devices.len(), 1);

    let device = devices.get("serial:ABC123").unwrap();
    assert_eq!(device.tty_path, dev.join("ttyUSB0"));
    assert_eq!(device.hub_devnode, "/dev/bus/usb/001/002");
    assert_eq!(device.hub_port, 2);
}

#[test]
fn falls_back_to_topology_device_key_without_usb_serial() {
    let temp = tempdir().unwrap();
    let sysfs = temp.path().join("sys");
    let dev = temp.path().join("dev");

    write_file(&sysfs.join("1-9/power_switchable"), "1");
    write_file(&sysfs.join("1-9/hub_devnode"), "/dev/bus/usb/009/009");
    fs::create_dir_all(sysfs.join("1-9.3/tty/ttyACM0")).unwrap();

    let devices = scan_sysfs(&sysfs, &dev).unwrap();
    assert!(devices.contains_key("topology:1-9.3"));
}

#[test]
fn discovers_devices_directly_under_a_power_switchable_root_hub() {
    let temp = tempdir().unwrap();
    let sysfs = temp.path().join("sys");
    let dev = temp.path().join("dev");

    write_file(&sysfs.join("usb1/power_switchable"), "1");
    write_file(&sysfs.join("usb1/hub_devnode"), "/dev/bus/usb/001/001");

    write_file(&sysfs.join("1-7/serial"), "DEF456");
    write_file(&sysfs.join("1-7/manufacturer"), "Silicon Labs");
    write_file(&sysfs.join("1-7/product"), "CP2102");
    fs::create_dir_all(sysfs.join("1-7/tty/ttyUSB0")).unwrap();

    let devices = scan_sysfs(&sysfs, &dev).unwrap();
    let device = devices.get("serial:DEF456").unwrap();

    assert_eq!(device.tty_path, dev.join("ttyUSB0"));
    assert_eq!(device.hub_devnode, "/dev/bus/usb/001/001");
    assert_eq!(device.hub_port, 7);
}

#[test]
fn rejects_devices_when_only_an_upstream_hub_is_power_switchable() {
    let temp = tempdir().unwrap();
    let sysfs = temp.path().join("sys");
    let dev = temp.path().join("dev");

    write_file(&sysfs.join("1-4/power_switchable"), "1");
    write_file(&sysfs.join("1-4/busnum"), "1");
    write_file(&sysfs.join("1-4/devnum"), "2");

    write_file(&sysfs.join("1-4.2/power_switchable"), "0");
    write_file(&sysfs.join("1-4.2/busnum"), "1");
    write_file(&sysfs.join("1-4.2/devnum"), "3");

    write_file(&sysfs.join("1-4.2.3/serial"), "UPSTREAM");
    fs::create_dir_all(sysfs.join("1-4.2.3/tty/ttyUSB0")).unwrap();

    let devices = scan_sysfs(&sysfs, &dev).unwrap();
    assert!(!devices.contains_key("serial:UPSTREAM"));
}

#[test]
fn ignores_symlink_loops_while_finding_tty() {
    let temp = tempdir().unwrap();
    let sysfs = temp.path().join("sys");
    let dev = temp.path().join("dev");

    write_file(&sysfs.join("1-8/power_switchable"), "1");
    write_file(&sysfs.join("1-8/hub_devnode"), "/dev/bus/usb/008/008");
    fs::create_dir_all(sysfs.join("1-8.4/1-8.4:1.0/ttyUSB0/tty/ttyUSB0")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        sysfs.join("1-8.4/1-8.4:1.0"),
        sysfs.join("1-8.4/1-8.4:1.0/driver"),
    )
    .unwrap();

    let devices = scan_sysfs(&sysfs, &dev).unwrap();
    let device = devices.get("topology:1-8.4").unwrap();
    assert_eq!(device.tty_path, dev.join("ttyUSB0"));
}
