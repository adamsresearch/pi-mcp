use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::error::{Result, SdkError};

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ServerMessage {
    Status {
        #[allow(dead_code)]
        connected: bool,
    },
    Error {
        message: String,
    },
}

pub struct UartStream {
    inner: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

impl UartStream {
    pub fn new(inner: WebSocketStream<MaybeTlsStream<TcpStream>>) -> Self {
        Self { inner }
    }

    pub async fn read(&mut self) -> Result<Bytes> {
        while let Some(message) = self.inner.next().await {
            match message? {
                Message::Binary(data) => return Ok(Bytes::from(data)),
                Message::Text(text) => match serde_json::from_str::<ServerMessage>(&text) {
                    Ok(ServerMessage::Status { .. }) => continue,
                    Ok(ServerMessage::Error { message }) => return Err(SdkError::Api(message)),
                    Err(_) => continue,
                },
                Message::Close(_) => return Err(SdkError::Api("websocket closed".to_string())),
                _ => {}
            }
        }

        Err(SdkError::Api("websocket closed".to_string()))
    }

    pub async fn write(&mut self, data: &[u8]) -> Result<()> {
        self.inner.send(Message::Binary(data.to_vec())).await?;
        Ok(())
    }
}
