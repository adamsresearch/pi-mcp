use std::path::PathBuf;

use clap::Parser;

#[derive(Debug, Clone, Parser)]
#[command(name = "remote-pi-web")]
pub struct ServerConfig {
    #[arg(long, env = "REMOTE_PI_BIND", default_value = "127.0.0.1:3000")]
    pub bind: String,
    #[arg(long, env = "REMOTE_PI_DB_PATH", default_value = "remote-pi.sqlite")]
    pub db_path: PathBuf,
    #[arg(long, env = "REMOTE_PI_ADMIN_PASSWORD")]
    pub admin_password: Option<String>,
}
