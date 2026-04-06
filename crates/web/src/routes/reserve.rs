use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Redirect;
use axum::Json;
use maud::Markup;

use crate::auth::{CurrentUser, SessionUser};
use crate::error::{AppError, AppResult};
use crate::models::{DeviceState, ReservationDto, ReserveRequest};
use crate::routes::ui;
use crate::state::AppState;

pub async fn reserve_device(
    CurrentUser(user): CurrentUser,
    State(state): State<AppState>,
    Json(request): Json<ReserveRequest>,
) -> AppResult<Json<ReservationDto>> {
    Ok(Json(reserve_device_impl(&state, user, request).await?))
}

pub async fn reserve_device_via_ui(
    SessionUser(user): SessionUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Markup> {
    let user_id = user.id;
    reserve_device_impl(
        &state,
        user,
        ReserveRequest {
            device_id: Some(id),
            tags: None,
        },
    )
    .await?;
    ui::render_devices_section(&state, user_id).await
}

pub async fn release_device_via_ui(
    SessionUser(user): SessionUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Redirect> {
    state.release_reservation(id, user.id)?;
    Ok(Redirect::to("/"))
}

pub async fn release_device_via_devices_ui(
    SessionUser(user): SessionUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Markup> {
    state.release_reservation(id, user.id)?;
    ui::render_devices_section(&state, user.id).await
}

pub async fn reserve_device_via_detail_ui(
    SessionUser(user): SessionUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Redirect> {
    reserve_device_impl(
        &state,
        user,
        ReserveRequest {
            device_id: Some(id),
            tags: None,
        },
    )
    .await?;
    Ok(Redirect::to(&format!("/device/{id}")))
}

pub async fn release_device_via_detail_ui(
    SessionUser(user): SessionUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Redirect> {
    state.release_reservation(id, user.id)?;
    Ok(Redirect::to(&format!("/device/{id}")))
}

async fn reserve_device_impl(
    state: &AppState,
    user: crate::auth::AuthUser,
    request: ReserveRequest,
) -> AppResult<ReservationDto> {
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
    Ok(ReservationDto {
        device_id: selected.id,
        device_name: selected.name,
        user_id: user.id,
        username: user.username,
    })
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
