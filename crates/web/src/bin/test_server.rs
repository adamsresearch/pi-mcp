use std::collections::HashMap;
use std::env;
use std::sync::Arc;

use remote_pi_device::mock::MockDeviceBackend;
use remote_pi_device::{DeviceInfo, DeviceManager};
use remote_pi_web::bootstrap::ensure_bootstrap_admin;
use remote_pi_web::db::Db;
use remote_pi_web::{app, AppState};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            std::env::var("RUST_LOG").unwrap_or_else(|_| "remote_pi_web=info".to_string()),
        )
        .init();

    let bind = env::var("REMOTE_PI_TEST_BIND").unwrap_or_else(|_| "127.0.0.1:0".to_string());
    let admin_password =
        env::var("REMOTE_PI_TEST_ADMIN_PASSWORD").unwrap_or_else(|_| "admin".to_string());
    let device_key =
        env::var("REMOTE_PI_TEST_DEVICE_KEY").unwrap_or_else(|_| "serial:py-board".to_string());
    let device_name =
        env::var("REMOTE_PI_TEST_DEVICE_NAME").unwrap_or_else(|_| "py-board".to_string());

    let db = Db::open_in_memory().await?;
    ensure_bootstrap_admin(&db, Some(admin_password)).await?;

    let device = DeviceInfo {
        usb_serial: device_key.strip_prefix("serial:").map(str::to_string),
        device_key: device_key.clone(),
        manufacturer: Some("Acme".to_string()),
        product: Some("Python Fixture Board".to_string()),
        usb_path: "test-usb-1".to_string(),
        tty_path: std::path::PathBuf::from("/dev/ttyPY0"),
        hub_location: "1-1".to_string(),
        hub_devnode: "/dev/bus/usb/001/002".to_string(),
        hub_port: 2,
    };
    let backend = MockDeviceBackend::new([device.clone()]);
    let state = AppState::new(db, DeviceManager::new(Arc::new(backend)));

    let mut tags = HashMap::new();
    tags.insert("board".to_string(), device_name.clone());
    state
        .create_device(
            &device_key,
            device.usb_serial.as_deref(),
            Some(&device_name),
            &tags,
        )
        .await?;

    let listener = TcpListener::bind(&bind).await?;
    let addr = listener.local_addr()?;
    println!("LISTENING http://{addr}");
    axum::serve(listener, app(state)).await?;
    Ok(())
}
