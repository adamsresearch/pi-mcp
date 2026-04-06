use std::collections::HashMap;

use axum::extract::{Form, Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use maud::Markup;
use serde::Deserialize;

use crate::auth::{CurrentUser, SessionUser};
use crate::error::{AppError, AppResult};
use crate::models::{
    DeviceDto, DeviceState, DiscoveredDeviceDto, RegisterDeviceRequest, UpdateDeviceRequest,
};
use crate::routes::ui;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub(crate) struct RegisterDeviceForm {
    device_key: String,
    name: Option<String>,
    tags_text: Option<String>,
}

pub async fn list_devices(
    CurrentUser(_user): CurrentUser,
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> AppResult<Json<Vec<DeviceDto>>> {
    let state_filter: Option<DeviceState> = query
        .get("state")
        .and_then(|s| serde_json::from_value(serde_json::Value::String(s.clone())).ok());
    let tag_filters = query
        .into_iter()
        .filter_map(|(key, value)| key.strip_prefix("tag.").map(|tag| (tag.to_string(), value)))
        .collect::<HashMap<_, _>>();

    let devices = state
        .reconcile()
        .await?
        .devices
        .into_iter()
        .filter(|device| match &state_filter {
            Some(expected) => device.state == *expected,
            None => true,
        })
        .filter(|device| {
            tag_filters
                .iter()
                .all(|(key, value)| device.tags.get(key) == Some(value))
        })
        .collect::<Vec<_>>();

    Ok(Json(devices))
}

pub async fn list_discovered_devices(
    CurrentUser(_user): CurrentUser,
    State(state): State<AppState>,
) -> AppResult<Json<Vec<DiscoveredDeviceDto>>> {
    Ok(Json(state.reconcile().await?.discovered))
}

pub async fn register_device(
    CurrentUser(_user): CurrentUser,
    State(state): State<AppState>,
    Json(request): Json<RegisterDeviceRequest>,
) -> AppResult<Json<DeviceDto>> {
    Ok(Json(register_device_impl(&state, request).await?))
}

pub(crate) async fn register_device_via_ui(
    SessionUser(user): SessionUser,
    State(state): State<AppState>,
    Form(form): Form<RegisterDeviceForm>,
) -> AppResult<Markup> {
    let request = register_request_from_form(form)?;
    register_device_impl(&state, request).await?;
    ui::render_devices_section(&state, user.id).await
}

async fn register_device_impl(
    state: &AppState,
    request: RegisterDeviceRequest,
) -> AppResult<DeviceDto> {
    let reconcile = state.reconcile().await?;
    if reconcile
        .devices
        .iter()
        .any(|device| device.device_key == request.device_key)
    {
        return Err(AppError::Conflict(
            "device is already registered".to_string(),
        ));
    }

    let discovered = reconcile
        .discovered
        .into_iter()
        .find(|device| device.device_key == request.device_key)
        .ok_or_else(|| AppError::BadRequest("device is not currently discoverable".to_string()))?;

    let tags = request.tags.unwrap_or_default();
    let created = state
        .create_device(
            &request.device_key,
            discovered.usb_serial.as_deref(),
            request.name.as_deref(),
            &tags,
        )
        .await?;

    Ok(DeviceDto {
        id: created.id,
        device_key: created.device_key,
        usb_serial: created.usb_serial.or(discovered.usb_serial),
        name: created.name,
        created: created.created,
        tags: created.tags,
        state: DeviceState::Online,
        manufacturer: discovered.manufacturer,
        product: discovered.product,
        tty_path: Some(discovered.tty_path),
        usb_path: Some(discovered.usb_path),
    })
}

fn register_request_from_form(form: RegisterDeviceForm) -> AppResult<RegisterDeviceRequest> {
    Ok(RegisterDeviceRequest {
        device_key: form.device_key,
        name: optional_trimmed(form.name),
        tags: parse_tags_text(form.tags_text)?,
    })
}

fn optional_trimmed(value: Option<String>) -> Option<String> {
    value.and_then(|value| {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

fn parse_tags_text(value: Option<String>) -> AppResult<Option<HashMap<String, String>>> {
    let Some(value) = optional_trimmed(value) else {
        return Ok(None);
    };

    let mut tags = HashMap::new();
    for entry in value.split(['\n', ',']) {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }

        let Some((key, val)) = entry.split_once('=') else {
            return Err(AppError::BadRequest(
                "tags must use key=value pairs separated by commas or newlines".to_string(),
            ));
        };
        let key = key.trim();
        let val = val.trim();
        if key.is_empty() || val.is_empty() {
            return Err(AppError::BadRequest(
                "tags must use non-empty key=value pairs".to_string(),
            ));
        }
        tags.insert(key.to_string(), val.to_string());
    }

    if tags.is_empty() {
        Ok(None)
    } else {
        Ok(Some(tags))
    }
}

pub async fn update_device(
    CurrentUser(_user): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(request): Json<UpdateDeviceRequest>,
) -> AppResult<Json<DeviceDto>> {
    let db_device = state
        .update_device(id, request.name.as_deref(), request.tags.as_ref())
        .await?;
    let cached = state.device_manager.cached();
    let runtime = cached.get(&db_device.device_key);
    let device_state = if runtime.is_none() {
        DeviceState::Offline
    } else if state.reservation_owner(db_device.id).is_some() {
        DeviceState::Reserved
    } else {
        DeviceState::Online
    };
    Ok(Json(DeviceDto {
        id: db_device.id,
        device_key: db_device.device_key.clone(),
        usb_serial: db_device
            .usb_serial
            .or_else(|| runtime.and_then(|info| info.usb_serial.clone())),
        name: db_device.name,
        created: db_device.created,
        tags: db_device.tags,
        state: device_state,
        manufacturer: runtime.and_then(|info| info.manufacturer.clone()),
        product: runtime.and_then(|info| info.product.clone()),
        tty_path: runtime.map(|info| info.tty_path.display().to_string()),
        usb_path: runtime.map(|info| info.usb_path.clone()),
    }))
}

pub async fn delete_device(
    CurrentUser(_user): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    delete_device_impl(&state, id).await
}

pub async fn delete_device_via_ui(
    SessionUser(user): SessionUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Markup> {
    delete_device_impl(&state, id).await?;
    ui::render_devices_section(&state, user.id).await
}

async fn delete_device_impl(state: &AppState, id: i64) -> AppResult<StatusCode> {
    if state.reservation_owner(id).is_some() {
        return Err(AppError::Conflict("device is reserved".to_string()));
    }

    if state.delete_device(id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(AppError::NotFound("device".to_string()))
    }
}

pub async fn rescan_devices(
    CurrentUser(_user): CurrentUser,
    State(state): State<AppState>,
) -> AppResult<Json<Vec<DeviceDto>>> {
    let devices = state.reconcile().await?.devices;
    Ok(Json(devices))
}

pub async fn rescan_devices_via_ui(
    SessionUser(user): SessionUser,
    State(state): State<AppState>,
) -> AppResult<Markup> {
    ui::render_devices_section(&state, user.id).await
}
