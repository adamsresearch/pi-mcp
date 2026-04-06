use axum::extract::{Form, Path, State};
use maud::Markup;

use crate::auth::{hash_secret, AdminUser};
use crate::error::AppResult;
use crate::models::{CreateUserForm, UpdateUserRoleForm};
use crate::routes::ui;
use crate::state::AppState;

pub async fn create_user_via_ui(
    AdminUser(admin): AdminUser,
    State(state): State<AppState>,
    Form(form): Form<CreateUserForm>,
) -> AppResult<Markup> {
    let is_admin = matches!(form.is_admin.as_deref(), Some("on" | "true" | "1"));
    let user = state
        .create_user(&form.username, &hash_secret(&form.password)?, is_admin)
        .await?;

    Ok(ui::user_list_item(&user, admin.id))
}

pub async fn set_user_role_via_ui(
    AdminUser(admin): AdminUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Form(form): Form<UpdateUserRoleForm>,
) -> AppResult<Markup> {
    let is_admin = matches!(form.is_admin.as_str(), "on" | "true" | "1");
    let user = state.set_user_admin(id, is_admin).await?;
    Ok(ui::user_list_item(&user, admin.id))
}
