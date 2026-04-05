use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Form, Path, Query, State};
use axum::response::Response;
use axum::Json;
use futures_util::{SinkExt, StreamExt};
use maud::Markup;
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::auth::{CurrentUser, SessionUser};
use crate::error::{AppError, AppResult};
use crate::models::{PowerRequest, ServerMessage, SocketControlMessage};
use crate::routes::ui;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct ConnectQuery {
    token: Option<String>,
}

pub async fn power_device(
    CurrentUser(user): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(request): Json<PowerRequest>,
) -> AppResult<()> {
    power_device_impl(&state, user.id, id, request).await
}

pub async fn power_device_via_ui(
    SessionUser(user): SessionUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Form(request): Form<PowerRequest>,
) -> AppResult<Markup> {
    power_device_impl(&state, user.id, id, request).await?;
    ui::render_devices_section(&state).await
}

async fn power_device_impl(
    state: &AppState,
    user_id: i64,
    id: i64,
    request: PowerRequest,
) -> AppResult<()> {
    let device = state
        .get_device(id)
        .await?
        .ok_or_else(|| AppError::NotFound("device".to_string()))?;
    state.ensure_reservation_owner(id, user_id).await?;
    state.power_device(&device.device_key, request.action).await
}

pub async fn ws_connect(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<ConnectQuery>,
    headers: axum::http::HeaderMap,
    ws: WebSocketUpgrade,
) -> AppResult<Response> {
    let Some(user) = state
        .authenticate_with_query_or_headers(&headers, query.token.as_deref())
        .await?
    else {
        return Err(AppError::Unauthorized);
    };

    let device = state
        .get_device(id)
        .await?
        .ok_or_else(|| AppError::NotFound("device".to_string()))?;
    state.ensure_reservation_owner(id, user.id).await?;
    if !state.device_is_online(&device.device_key).await {
        return Err(AppError::Conflict("device is offline".to_string()));
    }

    Ok(ws.on_upgrade(move |socket| handle_socket(socket, state, device.device_key)))
}

async fn handle_socket(socket: WebSocket, state: AppState, device_key: String) {
    let (mut sender, mut receiver) = socket.split();
    let serial = match state.device_manager.open_serial(&device_key).await {
        Ok(serial) => serial,
        Err(err) => {
            let _ = send_message(
                &mut sender,
                &ServerMessage::Error {
                    message: err.to_string(),
                },
            )
            .await;
            return;
        }
    };

    let _ = send_message(&mut sender, &ServerMessage::Status { connected: true }).await;
    let (mut serial_reader, mut serial_writer) = tokio::io::split(serial);
    let mut buffer = [0_u8; 8 * 1024];

    loop {
        tokio::select! {
            serial_result = serial_reader.read(&mut buffer) => {
                match serial_result {
                    Ok(0) => break,
                    Ok(read) => {
                        if sender.send(Message::Binary(buffer[..read].to_vec())).await.is_err() {
                            break;
                        }
                    }
                    Err(err) => {
                        let _ = send_message(&mut sender, &ServerMessage::Error { message: err.to_string() }).await;
                        break;
                    }
                }
            }
            ws_message = receiver.next() => {
                match ws_message {
                    Some(Ok(Message::Binary(data))) => {
                        if serial_writer.write_all(&data).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Text(text))) => {
                        if let Err(message) = handle_text_message(&state, &device_key, &text).await {
                            let _ = send_message(&mut sender, &ServerMessage::Error { message }).await;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(err)) => {
                        let _ = send_message(&mut sender, &ServerMessage::Error { message: err.to_string() }).await;
                        break;
                    }
                }
            }
        }
    }

    let _ = send_message(&mut sender, &ServerMessage::Status { connected: false }).await;
}

async fn handle_text_message(state: &AppState, device_key: &str, text: &str) -> Result<(), String> {
    let message: SocketControlMessage =
        serde_json::from_str(text).map_err(|err| format!("invalid control message: {err}"))?;
    let SocketControlMessage::Power { action } = message;
    state
        .power_device(device_key, action)
        .await
        .map_err(|err| err.to_string())
}

async fn send_message(
    sender: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    message: &ServerMessage,
) -> Result<(), axum::Error> {
    let payload = serde_json::to_string(message).expect("server message is serializable");
    sender.send(Message::Text(payload.into())).await
}
