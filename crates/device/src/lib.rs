pub mod discovery;
#[cfg(any(test, feature = "mock"))]
pub mod mock;
pub mod power;
pub mod serial;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::RwLock;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("device not found: {0}")]
    NotFound(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serial error: {0}")]
    Serial(#[from] tokio_serial::Error),
    #[error("discovery error: {0}")]
    Discovery(String),
    #[error("power error: {0}")]
    Power(String),
}

pub trait AsyncReadWrite: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T> AsyncReadWrite for T where T: AsyncRead + AsyncWrite + Send + Unpin {}

pub type BoxedAsyncReadWrite = Box<dyn AsyncReadWrite>;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PowerAction {
    On,
    Off,
    Cycle,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeviceInfo {
    pub device_key: String,
    pub usb_serial: Option<String>,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub usb_path: String,
    pub tty_path: PathBuf,
    pub hub_devnode: String,
    pub hub_port: u16,
}

#[async_trait]
pub trait DeviceBackend: Send + Sync + 'static {
    async fn scan(&self) -> Result<HashMap<String, DeviceInfo>>;
    async fn open_serial(&self, device_key: &str) -> Result<BoxedAsyncReadWrite>;
    async fn power_control(&self, device_key: &str, action: PowerAction) -> Result<()>;
}

#[derive(Clone)]
pub struct DeviceManager {
    backend: Arc<dyn DeviceBackend>,
    devices: Arc<RwLock<HashMap<String, DeviceInfo>>>,
}

impl DeviceManager {
    pub fn new(backend: Arc<dyn DeviceBackend>) -> Self {
        Self {
            backend,
            devices: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub async fn scan(&self) -> Result<HashMap<String, DeviceInfo>> {
        let scan = self.backend.scan().await?;
        *self.devices.write().await = scan.clone();
        Ok(scan)
    }

    pub fn cached(&self) -> HashMap<String, DeviceInfo> {
        self.devices
            .try_read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub async fn is_connected(&self, device_key: &str) -> bool {
        if self.devices.read().await.contains_key(device_key) {
            return true;
        }

        self.backend
            .scan()
            .await
            .map(|devices| devices.contains_key(device_key))
            .unwrap_or(false)
    }

    pub async fn open_serial(&self, device_key: &str) -> Result<BoxedAsyncReadWrite> {
        self.backend.open_serial(device_key).await
    }

    pub async fn power_control(&self, device_key: &str, action: PowerAction) -> Result<()> {
        self.backend.power_control(device_key, action).await
    }
}

#[derive(Debug, Clone)]
pub struct SystemDeviceBackend {
    sysfs_root: PathBuf,
    dev_root: PathBuf,
    baud_rate: u32,
}

impl Default for SystemDeviceBackend {
    fn default() -> Self {
        Self {
            sysfs_root: PathBuf::from("/sys/bus/usb/devices"),
            dev_root: PathBuf::from("/dev"),
            baud_rate: 115_200,
        }
    }
}

impl SystemDeviceBackend {
    pub fn new(
        sysfs_root: impl Into<PathBuf>,
        dev_root: impl Into<PathBuf>,
        baud_rate: u32,
    ) -> Self {
        Self {
            sysfs_root: sysfs_root.into(),
            dev_root: dev_root.into(),
            baud_rate,
        }
    }

    async fn current_devices(&self) -> Result<HashMap<String, DeviceInfo>> {
        let sysfs = self.sysfs_root.clone();
        let dev = self.dev_root.clone();
        tokio::task::spawn_blocking(move || discovery::scan_sysfs(&sysfs, &dev))
            .await
            .map_err(|err| Error::Discovery(format!("task join error: {err}")))?
    }

    async fn device_info(&self, device_key: &str) -> Result<DeviceInfo> {
        self.current_devices()
            .await?
            .remove(device_key)
            .ok_or_else(|| Error::NotFound(device_key.to_string()))
    }
}

#[async_trait]
impl DeviceBackend for SystemDeviceBackend {
    async fn scan(&self) -> Result<HashMap<String, DeviceInfo>> {
        self.current_devices().await
    }

    async fn open_serial(&self, device_key: &str) -> Result<BoxedAsyncReadWrite> {
        let info = self.device_info(device_key).await?;
        let tty_path = info.tty_path;
        let baud_rate = self.baud_rate;
        tokio::task::spawn_blocking(move || serial::open_serial(&tty_path, baud_rate))
            .await
            .map_err(|err| Error::Io(std::io::Error::new(std::io::ErrorKind::Other, err)))?
    }

    async fn power_control(&self, device_key: &str, action: PowerAction) -> Result<()> {
        let info = self.device_info(device_key).await?;
        if action == PowerAction::Cycle {
            let devnode = info.hub_devnode.clone();
            let port = info.hub_port;
            tokio::task::spawn_blocking(move || {
                power::power_control(&devnode, port, PowerAction::Off)
            })
            .await
            .map_err(|err| Error::Power(format!("task join error: {err}")))??;
            tokio::time::sleep(power::POWER_CYCLE_DELAY).await;
            let devnode = info.hub_devnode;
            let port = info.hub_port;
            tokio::task::spawn_blocking(move || {
                power::power_control(&devnode, port, PowerAction::On)
            })
            .await
            .map_err(|err| Error::Power(format!("task join error: {err}")))?
        } else {
            let devnode = info.hub_devnode;
            let port = info.hub_port;
            tokio::task::spawn_blocking(move || {
                power::power_control(&devnode, port, action)
            })
            .await
            .map_err(|err| Error::Power(format!("task join error: {err}")))?
        }
    }
}
