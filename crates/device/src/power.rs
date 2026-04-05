use std::fs::OpenOptions;
use std::os::fd::AsRawFd;
use std::time::Duration;

use nix::errno::Errno;

use crate::{Error, PowerAction, Result};

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsbCtrlTransfer {
    pub request_type: u8,
    pub request: u8,
    pub value: u16,
    pub index: u16,
    pub length: u16,
    pub timeout: u32,
    pub data: *mut u8,
}

nix::ioctl_readwrite!(usbdevfs_control, b'U', 0, UsbCtrlTransfer);

const USB_REQ_SET_FEATURE: u8 = 0x03;
const USB_REQ_CLEAR_FEATURE: u8 = 0x01;
const USB_REQ_GET_DESCRIPTOR: u8 = 0x06;
const USB_PORT_FEAT_POWER: u16 = 8;
const USB_RT_PORT: u8 = 0x23;
const USB_RT_HUB: u8 = 0xa0;
const USB_DT_HUB: u16 = 0x29;
const USB_DT_SS_HUB: u16 = 0x2a;
const USB_DT_HUB_U8: u8 = USB_DT_HUB as u8;
const USB_DT_SS_HUB_U8: u8 = USB_DT_SS_HUB as u8;
const HUB_CHAR_LPSM_MASK: u16 = 0x0003;
const HUB_CHAR_INDIVIDUAL_PORT_POWER: u16 = 0x0001;

pub fn build_ctrl_transfer(port: u16, on: bool) -> UsbCtrlTransfer {
    UsbCtrlTransfer {
        request_type: USB_RT_PORT,
        request: if on {
            USB_REQ_SET_FEATURE
        } else {
            USB_REQ_CLEAR_FEATURE
        },
        value: USB_PORT_FEAT_POWER,
        index: port,
        length: 0,
        timeout: 5_000,
        data: std::ptr::null_mut(),
    }
}

pub fn power_control(hub_devnode: &str, port: u16, action: PowerAction) -> Result<()> {
    match action {
        PowerAction::On => hub_port_power(hub_devnode, port, true),
        PowerAction::Off => hub_port_power(hub_devnode, port, false),
        PowerAction::Cycle => {
            hub_port_power(hub_devnode, port, false)?;
            hub_port_power(hub_devnode, port, true)
        }
    }
}

pub const POWER_CYCLE_DELAY: Duration = Duration::from_secs(2);

pub fn supports_per_port_power(hub_devnode: &str) -> Result<bool> {
    let fd = OpenOptions::new()
        .read(true)
        .write(true)
        .open(hub_devnode)
        .map_err(Error::Io)?;

    for descriptor_type in [USB_DT_HUB, USB_DT_SS_HUB] {
        let Some(characteristics) = read_hub_characteristics(fd.as_raw_fd(), descriptor_type)?
        else {
            continue;
        };
        return Ok(characteristics & HUB_CHAR_LPSM_MASK == HUB_CHAR_INDIVIDUAL_PORT_POWER);
    }

    Ok(false)
}

fn hub_port_power(hub_devnode: &str, port: u16, on: bool) -> Result<()> {
    let fd = OpenOptions::new()
        .read(true)
        .write(true)
        .open(hub_devnode)
        .map_err(Error::Io)?;

    let mut ctrl = build_ctrl_transfer(port, on);
    // SAFETY: The kernel expects a pointer to `UsbCtrlTransfer`, which has the
    // layout mirrored from `usbdevfs_ctrltransfer`.
    unsafe { usbdevfs_control(fd.as_raw_fd(), &mut ctrl) }
        .map_err(|err| Error::Power(format!("ioctl failed for {hub_devnode}: {err}")))?;
    Ok(())
}

fn read_hub_characteristics(fd: std::os::fd::RawFd, descriptor_type: u16) -> Result<Option<u16>> {
    let mut descriptor = [0u8; 8];
    let mut ctrl = UsbCtrlTransfer {
        request_type: USB_RT_HUB,
        request: USB_REQ_GET_DESCRIPTOR,
        value: descriptor_type << 8,
        index: 0,
        length: descriptor.len() as u16,
        timeout: 5_000,
        data: descriptor.as_mut_ptr(),
    };

    // SAFETY: The kernel expects a pointer to `UsbCtrlTransfer`, which has the
    // layout mirrored from `usbdevfs_ctrltransfer`.
    match unsafe { usbdevfs_control(fd, &mut ctrl) } {
        Ok(_) => Ok(hub_characteristics_from_descriptor(&descriptor)),
        Err(Errno::EPIPE) | Err(Errno::EINVAL) => Ok(None),
        Err(err) => Err(Error::Power(format!("hub descriptor query failed: {err}"))),
    }
}

fn hub_characteristics_from_descriptor(descriptor: &[u8]) -> Option<u16> {
    if descriptor.len() < 5 {
        return None;
    }

    match descriptor[1] {
        USB_DT_HUB_U8 | USB_DT_SS_HUB_U8 => {
            Some(u16::from_le_bytes([descriptor[3], descriptor[4]]))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::hub_characteristics_from_descriptor;

    #[test]
    fn parses_usb2_hub_characteristics() {
        let descriptor = [9, 0x29, 4, 0x09, 0x00, 0, 0, 0];
        assert_eq!(
            hub_characteristics_from_descriptor(&descriptor),
            Some(0x0009)
        );
    }

    #[test]
    fn parses_usb3_hub_characteristics() {
        let descriptor = [12, 0x2a, 4, 0xe9, 0x00, 0, 0, 0];
        assert_eq!(
            hub_characteristics_from_descriptor(&descriptor),
            Some(0x00e9)
        );
    }

    #[test]
    fn rejects_non_hub_descriptors() {
        let descriptor = [18, 0x01, 0, 0, 0];
        assert_eq!(hub_characteristics_from_descriptor(&descriptor), None);
    }
}
