use std::collections::HashMap;

use reqwest::Method;
use url::Url;

use crate::error::{Result, SdkError};
use crate::models::{
    ApiError, ApiKey, CreateApiKeyRequest, CreatedApiKey, Device, PowerRequest, Reservation,
    ReserveRequest,
};
use crate::stream::UartStream;

#[derive(Clone)]
pub struct Client {
    base_url: Url,
    api_key: String,
    http: reqwest::Client,
}

impl Client {
    pub fn new(base_url: &str, api_key: &str) -> Result<Self> {
        Ok(Self {
            base_url: Url::parse(base_url)?,
            api_key: api_key.to_string(),
            http: reqwest::Client::new(),
        })
    }

    pub async fn list_devices(
        &self,
        tags: Option<&HashMap<String, String>>,
    ) -> Result<Vec<Device>> {
        let mut url = self.base_url.join("/api/devices")?;
        if let Some(tags) = tags {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in tags {
                pairs.append_pair(&format!("tag.{key}"), value);
            }
        }
        self.send(Method::GET, url, Option::<&()>::None).await
    }

    pub async fn reserve(&self, request: ReserveRequest) -> Result<Reservation> {
        self.send(
            Method::POST,
            self.base_url.join("/api/reserve")?,
            Some(&request),
        )
        .await
    }

    pub async fn release(&self, device_id: i64) -> Result<()> {
        self.send_empty(
            Method::POST,
            self.base_url.join(&format!("/api/release/{device_id}"))?,
            Option::<&()>::None,
        )
        .await
    }

    pub async fn reservations(&self) -> Result<Vec<Reservation>> {
        self.send(
            Method::GET,
            self.base_url.join("/api/reservations")?,
            Option::<&()>::None,
        )
        .await
    }

    pub async fn power(&self, device_id: i64, action: remote_pi_device::PowerAction) -> Result<()> {
        self.send_empty(
            Method::POST,
            self.base_url
                .join(&format!("/api/devices/{device_id}/power"))?,
            Some(&PowerRequest { action }),
        )
        .await
    }

    pub async fn connect(&self, device_id: i64) -> Result<UartStream> {
        let mut ws_url = self.base_url.clone();
        let scheme = match ws_url.scheme() {
            "https" => "wss",
            _ => "ws",
        };
        ws_url
            .set_scheme(scheme)
            .map_err(|_| SdkError::Api("failed to set websocket scheme".to_string()))?;
        ws_url.set_path(&format!("/api/devices/{device_id}/connect"));
        ws_url.query_pairs_mut().append_pair("token", &self.api_key);

        let (stream, _) = tokio_tungstenite::connect_async(ws_url.as_str()).await?;
        Ok(UartStream::new(stream))
    }

    pub async fn list_api_keys(&self) -> Result<Vec<ApiKey>> {
        self.send(
            Method::GET,
            self.base_url.join("/api/keys")?,
            Option::<&()>::None,
        )
        .await
    }

    pub async fn create_api_key(&self, name: &str) -> Result<CreatedApiKey> {
        self.send(
            Method::POST,
            self.base_url.join("/api/keys")?,
            Some(&CreateApiKeyRequest {
                name: name.to_string(),
            }),
        )
        .await
    }

    pub async fn revoke_api_key(&self, id: i64) -> Result<()> {
        self.send_empty(
            Method::DELETE,
            self.base_url.join(&format!("/api/keys/{id}"))?,
            Option::<&()>::None,
        )
        .await
    }

    async fn send<B, T>(&self, method: Method, url: Url, body: Option<&B>) -> Result<T>
    where
        B: serde::Serialize + ?Sized,
        T: serde::de::DeserializeOwned,
    {
        let mut request = self.http.request(method, url).bearer_auth(&self.api_key);
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await?;
        parse_response(response).await
    }

    async fn send_empty<B>(&self, method: Method, url: Url, body: Option<&B>) -> Result<()>
    where
        B: serde::Serialize + ?Sized,
    {
        let mut request = self.http.request(method, url).bearer_auth(&self.api_key);
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(parse_error(response).await)
        }
    }
}

async fn parse_response<T: serde::de::DeserializeOwned>(response: reqwest::Response) -> Result<T> {
    if response.status().is_success() {
        Ok(response.json().await?)
    } else {
        Err(parse_error(response).await)
    }
}

async fn parse_error(response: reqwest::Response) -> SdkError {
    match response.json::<ApiError>().await {
        Ok(error) => SdkError::Api(error.error),
        Err(err) => SdkError::Http(err),
    }
}
