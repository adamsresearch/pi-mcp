pub mod auth;
pub mod bootstrap;
pub mod config;
pub mod db;
pub mod error;
pub mod models;
pub mod routes;
pub mod setup;
pub mod state;
pub mod test_support;

pub use state::AppState;

use axum::Router;
use tower_http::trace::TraceLayer;

pub fn app(state: AppState) -> Router {
    routes::router(state).layer(TraceLayer::new_for_http())
}
