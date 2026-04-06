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
use tracing::debug;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct UartConfig {
    pub baud_rate: u32,
}

impl Default for UartConfig {
    fn default() -> Self {
        Self {
            baud_rate: 115_200,
        }
    }
}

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
    pub hub_location: String,
    pub hub_devnode: String,
    pub hub_port: u16,
}

#[async_trait]
pub trait DeviceBackend: Send + Sync + 'static {
    async fn scan(&self) -> Result<HashMap<String, DeviceInfo>>;
    async fn open_serial(&self, device_key: &str, config: &UartConfig) -> Result<BoxedAsyncReadWrite>;
    async fn power_control(&self, info: DeviceInfo, action: PowerAction) -> Result<()>;
}

#[derive(Clone)]
pub struct DeviceManager {
    backend: Arc<dyn DeviceBackend>,
    devices: Arc<RwLock<HashMap<String, DeviceInfo>>>,
    known_devices: Arc<RwLock<HashMap<String, DeviceInfo>>>,
}

impl DeviceManager {
    pub fn new(backend: Arc<dyn DeviceBackend>) -> Self {
        Self {
            backend,
            devices: Arc::new(RwLock::new(HashMap::new())),
            known_devices: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub async fn scan(&self) -> Result<HashMap<String, DeviceInfo>> {
        let scan = self.backend.scan().await?;
        *self.devices.write().await = scan.clone();
        let mut known = self.known_devices.write().await;
        for (device_key, info) in &scan {
            known.insert(device_key.clone(), info.clone());
        }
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

    pub async fn open_serial(&self, device_key: &str, config: &UartConfig) -> Result<BoxedAsyncReadWrite> {
        self.backend.open_serial(device_key, config).await
    }

    pub async fn power_control(&self, device_key: &str, action: PowerAction) -> Result<()> {
        if let Some(info) = self.devices.read().await.get(device_key).cloned() {
            log_power_target("cached_scan", &info, action);
            return self.backend.power_control(info, action).await;
        }

        if let Ok(scan) = self.scan().await {
            if let Some(info) = scan.get(device_key).cloned() {
                log_power_target("fresh_scan", &info, action);
                return self.backend.power_control(info, action).await;
            }
        }

        if let Some(info) = self.known_devices.read().await.get(device_key).cloned() {
            log_power_target("last_known", &info, action);
            return self.backend.power_control(info, action).await;
        }

        Err(Error::NotFound(device_key.to_string()))
    }
}

#[derive(Debug, Clone)]
pub struct SystemDeviceBackend {
    sysfs_root: PathBuf,
    dev_root: PathBuf,
}

impl Default for SystemDeviceBackend {
    fn default() -> Self {
        Self {
            sysfs_root: PathBuf::from("/sys/bus/usb/devices"),
            dev_root: PathBuf::from("/dev"),
        }
    }
}

impl SystemDeviceBackend {
    pub fn new(
        sysfs_root: impl Into<PathBuf>,
        dev_root: impl Into<PathBuf>,
    ) -> Self {
        Self {
            sysfs_root: sysfs_root.into(),
            dev_root: dev_root.into(),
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

    async fn open_serial(&self, device_key: &str, config: &UartConfig) -> Result<BoxedAsyncReadWrite> {
        let info = self.device_info(device_key).await?;
        let tty_path = info.tty_path;
        let config = *config;
        debug!(
            device_key,
            tty_path = %tty_path.display(),
            baud_rate = config.baud_rate,
            "opening serial device"
        );
        tokio::task::spawn_blocking(move || serial::open_serial(&tty_path, &config))
            .await
            .map_err(|err| Error::Io(std::io::Error::new(std::io::ErrorKind::Other, err)))?
    }

    async fn power_control(&self, info: DeviceInfo, action: PowerAction) -> Result<()> {
        debug!(
            device_key = %info.device_key,
            hub_location = %info.hub_location,
            hub_devnode = %info.hub_devnode,
            hub_port = info.hub_port,
            usb_path = %info.usb_path,
            tty_path = %info.tty_path.display(),
            ?action,
            "issuing system power control"
        );
        let hub_location = info.hub_location;
        let port = info.hub_port;
        tokio::task::spawn_blocking(move || power::power_control(&hub_location, port, action))
            .await
            .map_err(|err| Error::Power(format!("task join error: {err}")))?
    }
}

fn log_power_target(source: &'static str, info: &DeviceInfo, action: PowerAction) {
    debug!(
        source,
        device_key = %info.device_key,
        hub_location = %info.hub_location,
        hub_devnode = %info.hub_devnode,
        hub_port = info.hub_port,
        usb_path = %info.usb_path,
        tty_path = %info.tty_path.display(),
        ?action,
        "resolved device power target"
    );
}
