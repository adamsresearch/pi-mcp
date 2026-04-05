use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;

use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::{DeviceState, ReservationDto, ReserveRequest};
use crate::state::AppState;

pub async fn reserve_device(
    CurrentUser(user): CurrentUser,
    State(state): State<AppState>,
    Json(request): Json<ReserveRequest>,
) -> AppResult<Json<ReservationDto>> {
    let reconcile = state.reconcile().await?;

    let selected = if let Some(device_id) = request.device_id {
        reconcile
            .devices
            .into_iter()
            .find(|device| device.id == device_id)
            .ok_or_else(|| AppError::NotFound("device".to_string()))?
    } else {
        let tags = request
            .tags
            .ok_or_else(|| AppError::BadRequest("device_id or tags is required".to_string()))?;
        reconcile
            .devices
            .into_iter()
            .find(|device| {
                device.state == DeviceState::Online
                    && tags
                        .iter()
                        .all(|(key, value)| device.tags.get(key) == Some(value))
            })
            .ok_or_else(|| AppError::NotFound("matching online device".to_string()))?
    };

    if selected.state != DeviceState::Online {
        return Err(AppError::Conflict(
            "device is offline or already reserved".to_string(),
        ));
    }

    state.try_reserve(selected.id, user.id)?;
    Ok(Json(ReservationDto {
        device_id: selected.id,
        device_name: selected.name,
        user_id: user.id,
        username: user.username,
    }))
}

pub async fn release_device(
    CurrentUser(user): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    state.release_reservation(id, user.id)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_reservations(
    CurrentUser(_user): CurrentUser,
    State(state): State<AppState>,
) -> AppResult<Json<Vec<ReservationDto>>> {
    Ok(Json(state.list_reservations().await?))
}
