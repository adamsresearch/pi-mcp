use std::sync::Arc;

use clap::{Parser, Subcommand};
use remote_pi_device::{DeviceManager, SystemDeviceBackend};
use remote_pi_web::bootstrap::ensure_bootstrap_admin;
use remote_pi_web::config::ServerConfig;
use remote_pi_web::db::Db;
use remote_pi_web::setup::SetupArgs;
use remote_pi_web::{app, AppState};
use tokio::net::TcpListener;
use tracing::info;

#[derive(Debug, Parser)]
#[command(name = "remote-pi-web")]
struct Cli {
    #[command(flatten)]
    server: ServerConfig,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    Setup(SetupArgs),
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    if let Some(Command::Setup(args)) = cli.command {
        return remote_pi_web::setup::run_setup(args);
    }

    serve(cli.server).await
}

async fn serve(config: ServerConfig) -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            std::env::var("RUST_LOG")
                .unwrap_or_else(|_| "remote_pi_web=info,tower_http=info".to_string()),
        )
        .init();
    let db = Db::open(&config.db_path).await?;
    let generated = ensure_bootstrap_admin(&db, config.admin_password.clone()).await?;
    if let Some(password) = generated {
        info!("bootstrap admin password: {password}");
    }

    let device_manager = DeviceManager::new(Arc::new(SystemDeviceBackend::default()));
    let state = AppState::new(db, device_manager);
    let listener = TcpListener::bind(config.bind).await?;

    info!("listening on {}", listener.local_addr()?);
    axum::serve(listener, app(state)).await?;
    Ok(())
}
