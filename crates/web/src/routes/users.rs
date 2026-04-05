use axum::extract::{Form, State};
use maud::{html, Markup};

use crate::auth::{hash_secret, AdminUser};
use crate::error::AppResult;
use crate::models::CreateUserForm;
use crate::state::AppState;

pub async fn create_user_via_ui(
    AdminUser(_admin): AdminUser,
    State(state): State<AppState>,
    Form(form): Form<CreateUserForm>,
) -> AppResult<Markup> {
    let is_admin = matches!(form.is_admin.as_deref(), Some("on" | "true" | "1"));
    let user = state
        .create_user(&form.username, &hash_secret(&form.password)?, is_admin)
        .await?;

    Ok(html! {
        li {
            strong { (user.username) }
            " "
            @if user.is_admin {
                span { "(admin)" }
            }
        }
    })
}
