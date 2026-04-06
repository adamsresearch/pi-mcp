use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use remote_pi_device::mock::MockDeviceBackend;
use remote_pi_device::{DeviceInfo, DeviceManager};
use reqwest::header::{HeaderMap, HeaderValue, COOKIE};
use reqwest::Client;
use serde_json::json;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use crate::bootstrap::ensure_bootstrap_admin;
use crate::db::Db;
use crate::models::{CreatedApiKeyDto, DeviceDto, RegisterDeviceRequest, ReserveRequest};
use crate::{app, AppState};

pub struct TestApp {
    base_url: String,
    admin_cookie: String,
    backend: MockDeviceBackend,
    server: JoinHandle<()>,
}

impl TestApp {
    pub async fn spawn() -> Self {
        Self::spawn_with_backend(MockDeviceBackend::default()).await
    }

    pub async fn spawn_with_backend(backend: MockDeviceBackend) -> Self {
        let db = Db::open_in_memory().await.unwrap();
        ensure_bootstrap_admin(&db, Some("admin".to_string()))
            .await
            .unwrap();

        let state = AppState::new(db, DeviceManager::new(Arc::new(backend.clone())));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, app(state)).await.unwrap();
        });

        let mut app = Self {
            base_url: format!("http://{addr}"),
            admin_cookie: String::new(),
            backend,
            server,
        };
        app.wait_ready().await;
        app.admin_cookie = app.login_cookie("admin", "admin").await;
        app
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn client(&self) -> Client {
        self.authenticated_client(&self.admin_cookie)
    }

    pub fn backend(&self) -> MockDeviceBackend {
        self.backend.clone()
    }

    pub async fn wait_ready(&self) {
        for _ in 0..20 {
            if self
                .raw_client()
                .get(format!("{}/", self.base_url))
                .send()
                .await
                .is_ok()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("test app did not become ready");
    }

    pub async fn session_client(&self, username: &str, password: &str) -> Client {
        let cookie = self.login_cookie(username, password).await;
        self.authenticated_client(&cookie)
    }

    async fn login_cookie(&self, username: &str, password: &str) -> String {
        let response = self
            .raw_client()
            .post(format!("{}/api/login", self.base_url))
            .json(&json!({
                "username": username,
                "password": password,
            }))
            .send()
            .await
            .unwrap();
        assert!(response.status().is_success());
        response
            .headers()
            .get("set-cookie")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .map(str::to_string)
            .expect("login should return session cookie")
    }

    pub async fn create_api_key(&self, name: &str) -> String {
        let response = self
            .client()
            .post(format!("{}/api/keys", self.base_url))
            .json(&json!({ "name": name }))
            .send()
            .await
            .unwrap();
        assert!(response.status().is_success());
        response.json::<CreatedApiKeyDto>().await.unwrap().key
    }

    pub async fn create_user_via_ui(&self, username: &str, password: &str, is_admin: bool) {
        let mut params = vec![("username", username), ("password", password)];
        if is_admin {
            params.push(("is_admin", "on"));
        }
        let response = self
            .client()
            .post(format!("{}/users", self.base_url))
            .form(&params)
            .send()
            .await
            .unwrap();
        assert!(response.status().is_success());
    }

    pub async fn add_connected_device(
        &self,
        device_key: &str,
        usb_serial: Option<&str>,
    ) -> DeviceInfo {
        let info = DeviceInfo {
            device_key: device_key.to_string(),
            usb_serial: usb_serial.map(str::to_string),
            manufacturer: Some("Acme".to_string()),
            product: Some("Mock Board".to_string()),
            usb_path: format!("usb-{}", device_key.replace(':', "-")),
            tty_path: std::path::PathBuf::from(format!("/dev/{}", device_key.replace(':', "_"))),
            hub_location: "1-1".to_string(),
            hub_devnode: "/dev/bus/usb/001/002".to_string(),
            hub_port: 2,
        };
        self.backend.insert_device(info.clone()).await;
        info
    }

    pub async fn register_device(
        &self,
        device_key: &str,
        name: Option<&str>,
        tags: Option<HashMap<String, String>>,
    ) -> DeviceDto {
        let response = self
            .client()
            .post(format!("{}/api/devices", self.base_url))
            .json(&RegisterDeviceRequest {
                device_key: device_key.to_string(),
                name: name.map(str::to_string),
                tags,
            })
            .send()
            .await
            .unwrap();
        assert!(
            response.status().is_success(),
            "{}",
            response.text().await.unwrap()
        );
        response.json::<DeviceDto>().await.unwrap()
    }

    pub async fn add_and_register_device(&self, device_key: &str, name: Option<&str>) -> DeviceDto {
        let serial = device_key
            .strip_prefix("serial:")
            .map(str::to_string)
            .or_else(|| Some(device_key.to_string()));
        self.add_connected_device(device_key, serial.as_deref())
            .await;
        let mut tags = HashMap::new();
        if let Some(name) = name {
            tags.insert("board".to_string(), name.to_string());
        }
        self.register_device(device_key, name, Some(tags)).await
    }

    pub async fn reserve_device(&self, device_id: i64) {
        let response = self
            .client()
            .post(format!("{}/api/reserve", self.base_url))
            .json(&ReserveRequest {
                device_id: Some(device_id),
                tags: None,
            })
            .send()
            .await
            .unwrap();
        assert!(response.status().is_success());
    }

    pub fn unauthenticated_client(&self) -> Client {
        self.raw_client()
    }

    fn raw_client(&self) -> Client {
        Client::builder().build().unwrap()
    }

    fn authenticated_client(&self, cookie: &str) -> Client {
        let mut headers = HeaderMap::new();
        headers.insert(COOKIE, HeaderValue::from_str(cookie).unwrap());
        Client::builder().default_headers(headers).build().unwrap()
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        self.server.abort();
    }
}
