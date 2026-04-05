use axum::extract::State;
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::Json;
use tracing::debug;

use crate::auth::{
    build_session_cookie, clear_session_cookie, generate_token, session_token_from_headers,
    verify_secret, CurrentUser,
};
use crate::error::{AppError, AppResult};
use crate::models::{LoginRequest, MeDto};
use crate::state::AppState;

pub async fn login(
    State(state): State<AppState>,
    Json(request): Json<LoginRequest>,
) -> AppResult<(HeaderMap, Json<MeDto>)> {
    debug!(username = %request.username, "login attempt");
    let Some((user, pw_hash)) = state.get_user_by_username(&request.username).await? else {
        debug!(username = %request.username, "login failed: unknown user");
        return Err(AppError::Unauthorized);
    };

    if !verify_secret(&request.password, &pw_hash) {
        debug!(username = %request.username, "login failed: invalid password");
        return Err(AppError::Unauthorized);
    }

    let token = generate_token(32);
    state.create_session(token.clone(), user.clone());

    let mut headers = HeaderMap::new();
    headers.insert(
        SET_COOKIE,
        HeaderValue::from_str(&build_session_cookie(&token))?,
    );

    debug!(username = %user.username, user_id = user.id, "login succeeded");

    Ok((
        headers,
        Json(MeDto {
            id: user.id,
            username: user.username,
            is_admin: user.is_admin,
        }),
    ))
}

pub async fn logout(
    CurrentUser(_user): CurrentUser,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<(StatusCode, HeaderMap)> {
    if let Some(token) = session_token_from_headers(&headers) {
        state.remove_session(&token);
    }

    let mut response_headers = HeaderMap::new();
    response_headers.insert(SET_COOKIE, HeaderValue::from_str(&clear_session_cookie())?);
    Ok((StatusCode::NO_CONTENT, response_headers))
}

pub async fn me(CurrentUser(user): CurrentUser) -> Json<MeDto> {
    Json(MeDto {
        id: user.id,
        username: user.username,
        is_admin: user.is_admin,
    })
}
