use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use maud::{html, Markup};

use crate::auth::{generate_token, hash_secret, CurrentUser, SessionUser};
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

pub async fn create_key_via_ui(
    SessionUser(user): SessionUser,
    State(state): State<AppState>,
    axum::extract::Form(form): axum::extract::Form<CreateApiKeyRequest>,
) -> AppResult<Markup> {
    let raw_key = generate_token(32);
    let key_hash = hash_secret(&raw_key)?;
    let prefix = key_prefix(&raw_key);
    let record = state
        .create_api_key(user.id, &form.name, &key_hash, &prefix)
        .await?;

    Ok(html! {
        li {
            code { (record.name) }
            " — "
            (record.created)
            " "
            form method="post" action=(format!("/keys/{}/delete", record.id)) style="display:inline" {
                button
                    type="submit"
                    hx-post=(format!("/keys/{}/delete", record.id))
                    hx-target="closest li"
                    hx-swap="outerHTML"
                    hx-confirm="Revoke this key?" { "revoke" }
            }
        }
        div id="key-flash" hx-swap-oob="true" {
            div
                class="flash flash-copy"
                role="button"
                tabindex="0"
                title="Click to copy"
                data-copy=(&raw_key)
                onclick="copyFlash(this)"
                onkeydown="if(event.key==='Enter'||event.key===' '){event.preventDefault();copyFlash(this)}"
            {
                "Key created (copy now, it won't be shown again): "
                code { (raw_key) }
                span class="muted" data-copy-hint="" { " click to copy" }
            }
        }
    })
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

pub async fn delete_key_via_ui(
    SessionUser(user): SessionUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Markup> {
    state.delete_api_key(user.id, id).await?;
    Ok(html! { "" })
}
