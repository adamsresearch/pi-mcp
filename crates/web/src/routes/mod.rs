pub mod auth;
pub mod connect;
pub mod devices;
pub mod keys;
pub mod reserve;
pub mod ui;
pub mod users;

use axum::routing::{delete, get, post, put};
use axum::Router;

use crate::state::AppState;

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(ui::root))
        .route("/login", get(ui::login_page))
        .route("/devices", get(ui::devices_page))
        .route("/devices/rescan", post(devices::rescan_devices_via_ui))
        .route("/devices/register", post(devices::register_device_via_ui))
        .route("/devices/:id/delete", post(devices::delete_device_via_ui))
        .route("/devices/:id/reserve", post(reserve::reserve_device_via_ui))
        .route(
            "/devices/:id/release",
            post(reserve::release_device_via_devices_ui),
        )
        .route("/devices/:id/power", post(connect::power_device_via_ui))
        .route(
            "/device/:id/reserve",
            post(reserve::reserve_device_via_detail_ui),
        )
        .route(
            "/device/:id/release",
            post(reserve::release_device_via_detail_ui),
        )
        .route("/device/:id", get(ui::device_console))
        .route("/release/:id", post(reserve::release_device_via_ui))
        .route("/keys", get(ui::keys).post(keys::create_key_via_ui))
        .route("/keys/:id/delete", post(keys::delete_key_via_ui))
        .route("/users", get(ui::users).post(users::create_user_via_ui))
        .route("/users/:id/role", post(users::set_user_role_via_ui))
        .nest(
            "/api",
            Router::new()
                .route("/login", post(auth::login))
                .route("/logout", post(auth::logout))
                .route("/me", get(auth::me))
                .route("/keys", get(keys::list_keys).post(keys::create_key))
                .route("/keys/:id", delete(keys::delete_key))
                .route(
                    "/devices",
                    get(devices::list_devices).post(devices::register_device),
                )
                .route("/devices/discovered", get(devices::list_discovered_devices))
                .route("/devices/rescan", post(devices::rescan_devices))
                .route(
                    "/devices/:id",
                    put(devices::update_device).delete(devices::delete_device),
                )
                .route("/devices/:id/power", post(connect::power_device))
                .route("/devices/:id/connect", get(connect::ws_connect))
                .route("/reserve", post(reserve::reserve_device))
                .route("/release/:id", post(reserve::release_device))
                .route("/reservations", get(reserve::list_reservations)),
        )
        .with_state(state)
}
