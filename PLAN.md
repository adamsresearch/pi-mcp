# Remote Pi

## Idea

The research group works with Raspberry Pis (bare metal, no OS) and
needs to remotely program them. luckily, the Pis already have
pre-written bootloaders on their SD cards. The host machine interacts
with the Pi's bootloader to upload code and interact with running
programs over a UART-to-USB bridge.

Researchers want to programmatically and interactively access Pis from anywhere (their AI agents, their terminal, their Jupyter notebooks, etc.). 

To power the Pis, we use special USB hubs with external power supplies. Luckily, these support the power cycle ioctl, giving us a way to reset the Pis remotely.

We would like to
- colocate all the lab's Pis on a single machine with many dongles (remember: no power issues b/c of external PSU)
- give researchers remote access to the Pis with similar capabilities as if the Pi was plugged in to their machine
- have researchers "check out" Pis for remote access (dynamic allocation)
- support search & selection out of the Pi inventory by Pi properties such as:
	- Pi SKU
	- SD card SKU
	- Attached peripherals
	
## Interface

The API should be something like
* List all Pis
* Reserve a Pi (with requested properties)
* Release a Pi
* Interact with a reserved Pi
  * Bidirectional stream of bytes wired up to the UART
  * Power off/power on/power cycle
  
Researchers are identified via user accounts & API keys

This is provided through various channels:
- a web UI that also supports the user & key management
- a network API & an SDK in Python and Rust
- a CLI (using the Rust SDK) 

## Architecture

The project is primarily in Rust with the following top-level crates:
- web: the web UI, webserver, & DB
- rpi: the management structures for the RPi
- sdk: the Rust SDK

The Python SDK is vendored in, NOT wrapping in PyO3

### Web

The source-of-truth of the API should be singular and in `docs/`

Technical choices:
- maud
- tailwind.css (can compile directly with `build.rs`!)
- sqlite
- htmx

Authentication:
- simple username/password
- users make API keys
- CLI requires API key

Persistence:
- user information persists in an sqlite DB
- rpi information _also_ persists in an sqlite DB; the CP21XX USB to UART bridge controllers we use all have serials like `1c762f96c112f01180c07074801f8d56`
- Pi reservations are in-memory

### RPis

RPis are configured through the web UI with tags.

The RPis aree accessed through CS210X USB to UART controllers.

Power control should be true VBUS control and be done kind of like:

```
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

and

```
use std::fs;
use std::path::Path;

/// Given a device like "1-4.2", returns ("/dev/bus/usb/BBB/DDD", port_number)
/// for its parent hub.
fn find_parent_hub(device: &str) -> std::io::Result<(String, u16)> {
    // "1-4.2" -> parent is "1-4", port is 2
    // "1-4"   -> parent is "1-0:1.0"'s device, port is 4
    let dev_path = Path::new("/sys/bus/usb/devices").join(device);

    // The port number is the last component after the final '.' or '-'
    let port: u16 = device
        .rsplit_once('.')
        .or_else(|| device.rsplit_once('-'))
        .map(|(_, p)| p.parse().unwrap())
        .unwrap();

    // Walk up to the parent hub
    let parent = fs::canonicalize(dev_path.join(".."))?;
    let busnum: u16 = fs::read_to_string(parent.join("busnum"))?.trim().parse().unwrap();
    let devnum: u16 = fs::read_to_string(parent.join("devnum"))?.trim().parse().unwrap();

    Ok((format!("/dev/bus/usb/{:03}/{:03}", busnum, devnum), port))
}
```

### API

The API should be something like HTTP or WebSockets for the streaming, whatever makes sense this is TBD
