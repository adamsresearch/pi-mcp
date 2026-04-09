use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use async_trait::async_trait;
use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::RwLock;

use crate::{
    BoxedAsyncReadWrite, DeviceBackend, DeviceInfo, DeviceKey, Error, PowerAction, Result,
    UartConfig,
};

/// A function that handles the "device side" of a serial connection.
pub type SerialHandler =
    Arc<dyn Fn(DuplexStream) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

fn echo_handler() -> SerialHandler {
    Arc::new(|mut server: DuplexStream| {
        Box::pin(async move {
            let mut buffer = vec![0_u8; 8 * 1024];
            loop {
                match server.read(&mut buffer).await {
                    Ok(0) => break,
                    Ok(read) => {
                        if server.write_all(&buffer[..read]).await.is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        })
    })
}

#[derive(Debug, Default)]
struct MockState {
    devices: HashMap<String, DeviceInfo>,
    known_devices: HashMap<String, DeviceInfo>,
    power_calls: Vec<(DeviceKey, PowerAction)>,
}

#[derive(Clone)]
pub struct MockDeviceBackend {
    state: Arc<RwLock<MockState>>,
    serial_handler: SerialHandler,
}

impl Default for MockDeviceBackend {
    fn default() -> Self {
        Self {
            state: Arc::new(RwLock::new(MockState::default())),
            serial_handler: echo_handler(),
        }
    }
}

impl std::fmt::Debug for MockDeviceBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockDeviceBackend")
            .field("state", &self.state)
            .finish()
    }
}

impl MockDeviceBackend {
    pub fn new(devices: impl IntoIterator<Item = DeviceInfo>) -> Self {
        let mut map = HashMap::new();
        for device in devices {
            map.insert(device.device_key.to_string(), device);
        }

        Self {
            state: Arc::new(RwLock::new(MockState {
                known_devices: map.clone(),
                devices: map,
                power_calls: Vec::new(),
            })),
            serial_handler: echo_handler(),
        }
    }

    /// Set a custom handler for the device side of serial connections.
    /// The handler receives the device-side DuplexStream and can implement
    /// any protocol (e.g. a bootloader pi simulator).
    pub fn with_serial_handler(mut self, handler: SerialHandler) -> Self {
        self.serial_handler = handler;
        self
    }

    pub async fn set_devices(&self, devices: impl IntoIterator<Item = DeviceInfo>) {
        let mut state = self.state.write().await;
        state.devices.clear();
        state.known_devices.clear();
        for device in devices {
            let key = device.device_key.to_string();
            state.devices.insert(key.clone(), device.clone());
            state.known_devices.insert(key, device);
        }
    }

    pub async fn insert_device(&self, device: DeviceInfo) {
        let mut state = self.state.write().await;
        let key = device.device_key.to_string();
        state.known_devices.insert(key.clone(), device.clone());
        state.devices.insert(key, device);
    }

    pub async fn remove_device(&self, device_key: &str) {
        self.state.write().await.devices.remove(device_key);
    }

    pub async fn power_calls(&self) -> Vec<(DeviceKey, PowerAction)> {
        self.state.read().await.power_calls.clone()
    }
}

#[async_trait]
impl DeviceBackend for MockDeviceBackend {
    async fn scan(&self) -> Result<HashMap<String, DeviceInfo>> {
        Ok(self.state.read().await.devices.clone())
    }

    async fn open_serial(
        &self,
        device_key: &str,
        _config: &UartConfig,
    ) -> Result<BoxedAsyncReadWrite> {
        if !self.state.read().await.devices.contains_key(device_key) {
            return Err(Error::NotFound(device_key.to_string()));
        }

        let (client, server) = duplex(8 * 1024);
        let handler = self.serial_handler.clone();
        tokio::spawn(handler(server));

        Ok(Box::new(client))
    }

    async fn power_control(&self, info: DeviceInfo, action: PowerAction) -> Result<()> {
        let mut state = self.state.write().await;
        let key = info.device_key.to_string();
        if !state.known_devices.contains_key(&key) {
            return Err(Error::NotFound(key));
        }

        state.power_calls.push((info.device_key, action));
        Ok(())
    }
}
