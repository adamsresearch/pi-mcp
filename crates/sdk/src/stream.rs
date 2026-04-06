use std::collections::VecDeque;

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::error::{Result, SdkError};
use crate::models::ControlMessage;

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ServerMessage {
    Status {
        #[allow(dead_code)]
        connected: bool,
    },
    Error {
        message: String,
    },
    UartConfigured {
        #[allow(dead_code)]
        baud_rate: u32,
    },
}

pub struct UartStream {
    inner: WebSocketStream<MaybeTlsStream<TcpStream>>,
    /// Buffered data that should be returned before reading from the WebSocket.
    pending: VecDeque<Bytes>,
}

impl std::fmt::Debug for UartStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UartStream").finish_non_exhaustive()
    }
}

impl UartStream {
    pub fn new(inner: WebSocketStream<MaybeTlsStream<TcpStream>>) -> Self {
        Self {
            inner,
            pending: VecDeque::new(),
        }
    }

    /// Push data to the front of the read queue. The next call to `read()`
    /// will return this data before reading from the WebSocket.
    pub(crate) fn push_pending(&mut self, data: Bytes) {
        if !data.is_empty() {
            self.pending.push_back(data);
        }
    }

    pub async fn read(&mut self) -> Result<Bytes> {
        if let Some(data) = self.pending.pop_front() {
            return Ok(data);
        }

        while let Some(message) = self.inner.next().await {
            match message? {
                Message::Binary(data) => return Ok(Bytes::from(data)),
                Message::Text(text) => match serde_json::from_str::<ServerMessage>(&text) {
                    Ok(ServerMessage::Status { .. }) => continue,
                    Ok(ServerMessage::UartConfigured { .. }) => continue,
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

    /// Send a JSON control message to the server via a text WebSocket frame.
    pub async fn send_control(&mut self, message: &ControlMessage) -> Result<()> {
        let text = serde_json::to_string(message)?;
        self.inner.send(Message::Text(text.into())).await?;
        Ok(())
    }

    /// Reconfigure the server-side UART. Sends a `set_uart` control message
    /// and waits for the `uart_configured` acknowledgment.
    pub async fn set_uart(&mut self, baud_rate: u32) -> Result<()> {
        self.send_control(&ControlMessage::SetUart { baud_rate })
            .await?;
        // Wait for the UartConfigured acknowledgment
        while let Some(message) = self.inner.next().await {
            match message? {
                Message::Text(text) => match serde_json::from_str::<ServerMessage>(&text) {
                    Ok(ServerMessage::UartConfigured { .. }) => return Ok(()),
                    Ok(ServerMessage::Error { message }) => return Err(SdkError::Api(message)),
                    Ok(ServerMessage::Status { .. }) => continue,
                    Err(_) => continue,
                },
                Message::Binary(_) => continue,
                Message::Close(_) => {
                    return Err(SdkError::Api("websocket closed".to_string()))
                }
                _ => {}
            }
        }
        Err(SdkError::Api("websocket closed".to_string()))
    }
}
