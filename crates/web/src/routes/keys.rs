use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;

use crate::auth::{generate_token, hash_secret, CurrentUser};
use crate::error::{AppError, AppResult};
use crate::models::{CreateApiKeyRequest, CreatedApiKeyDto};
use crate::state::{key_prefix, AppState};

pub async fn list_keys(
    CurrentUser(user): CurrentUser,
    State(state): State<AppState>,
) -> AppResult<Json<Vec<crate::models::ApiKeyDto>>> {
    Ok(Json(state.list_api_keys(user.id).await?))
}

pub async fn create_key(
    CurrentUser(user): CurrentUser,
    State(state): State<AppState>,
    Json(request): Json<CreateApiKeyRequest>,
) -> AppResult<Json<CreatedApiKeyDto>> {
    let raw_key = generate_token(32);
    let key_hash = hash_secret(&raw_key)?;
    let prefix = key_prefix(&raw_key);
    let record = state
        .create_api_key(user.id, &request.name, &key_hash, &prefix)
        .await?;

    Ok(Json(CreatedApiKeyDto {
        id: record.id,
        name: record.name,
        created: record.created,
        last_used: record.last_used,
        key: raw_key,
    }))
}

pub async fn delete_key(
    CurrentUser(user): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    if state.delete_api_key(user.id, id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(AppError::NotFound("api key".to_string()))
    }
}
