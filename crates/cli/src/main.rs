use std::path::PathBuf;
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use directories::ProjectDirs;
use remote_pi_device::PowerAction;
use remote_pi_sdk::{Client, ReserveRequest};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use remote_pi_sdk::{BootloaderConfig, bootload};

#[derive(Debug, Parser)]
#[command(name = "remote-pi-cli")]
struct Cli {
    #[arg(long, env = "REMOTE_PI_SERVER")]
    server: Option<String>,
    #[arg(long, env = "REMOTE_PI_KEY")]
    key: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    List,
    Reserve {
        #[arg(long)]
        id: Option<i64>,
        #[arg(long = "tag")]
        tags: Vec<String>,
    },
    Release {
        device_id: i64,
    },
    Connect {
        device_id: i64,
    },
    Bootload {
        device_id: i64,
        /// Path to the binary to upload
        binary: PathBuf,
        /// Timeout in seconds waiting for the pi
        #[arg(long, default_value_t = 10)]
        timeout: u64,
    },
    Power {
        device_id: i64,
        action: PowerArg,
    },
    Keys {
        #[command(subcommand)]
        command: KeyCommand,
    },
}

#[derive(Debug, Subcommand)]
enum KeyCommand {
    List,
    Create { name: String },
    Revoke { id: i64 },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum PowerArg {
    On,
    Off,
    Cycle,
}

impl From<PowerArg> for PowerAction {
    fn from(arg: PowerArg) -> Self {
        match arg {
            PowerArg::On => Self::On,
            PowerArg::Off => Self::Off,
            PowerArg::Cycle => Self::Cycle,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct FileConfig {
    server: Option<String>,
    key: Option<String>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let file_config = load_config_file().unwrap_or_default();
    let server = cli
        .server
        .or(file_config.server)
        .ok_or("missing server, set --server or REMOTE_PI_SERVER")?;
    let key = cli
        .key
        .or(file_config.key)
        .ok_or("missing key, set --key or REMOTE_PI_KEY")?;

    let client = Client::new(&server, &key)?;
    match cli.command {
        Command::List => {
            for device in client.list_devices(None).await? {
                println!(
                    "{}\t{}\t{}",
                    device.id,
                    device.name.unwrap_or(device.device_key),
                    device.state
                );
            }
        }
        Command::Reserve { id, tags } => {
            let tags = (!tags.is_empty()).then(|| {
                tags.into_iter()
                    .filter_map(|pair| {
                        pair.split_once('=')
                            .map(|(k, v)| (k.to_string(), v.to_string()))
                    })
                    .collect()
            });
            let reservation = client
                .reserve(ReserveRequest {
                    device_id: id,
                    tags,
                })
                .await?;
            println!(
                "{}\t{}",
                reservation.device_id,
                reservation
                    .device_name
                    .unwrap_or_else(|| "reserved".to_string())
            );
        }
        Command::Release { device_id } => {
            client.release(device_id).await?;
        }
        Command::Connect { device_id } => {
            let mut stream = client.connect(device_id).await?;
            let mut stdin = tokio::io::stdin();
            let mut stdout = tokio::io::stdout();
            let mut buffer = [0_u8; 1024];

            loop {
                tokio::select! {
                    read = stdin.read(&mut buffer) => {
                        match read? {
                            0 => {
                                if let Ok(Ok(data)) =
                                    tokio::time::timeout(Duration::from_millis(200), stream.read()).await
                                {
                                    stdout.write_all(&data).await?;
                                    stdout.flush().await?;
                                }
                                break;
                            }
                            n => stream.write(&buffer[..n]).await?,
                        }
                    }
                    data = stream.read() => {
                        let data = data?;
                        stdout.write_all(&data).await?;
                        stdout.flush().await?;
                    }
                }
            }
        }
        Command::Bootload {
            device_id,
            binary,
            timeout,
        } => {
            let code = std::fs::read(&binary)?;
            eprintln!(
                "bootloading {} ({} bytes) to device {}...",
                binary.display(),
                code.len(),
                device_id
            );
            let stream = client.connect(device_id).await?;
            let config = BootloaderConfig {
                timeout: Duration::from_secs(timeout),
                ..Default::default()
            };
            let result = bootload(stream, &code, &config, |output| {
                let _ = std::io::Write::write_all(&mut std::io::stderr(), output);
            })
            .await?;
            eprintln!("boot successful!");
            // Enter echo mode: forward all pi output to stdout
            let mut stream = result.stream;
            let mut stdout = tokio::io::stdout();
            loop {
                match stream.read().await {
                    Ok(data) => {
                        stdout.write_all(&data).await?;
                        stdout.flush().await?;
                    }
                    Err(_) => break,
                }
            }
        }
        Command::Power { device_id, action } => {
            client.power(device_id, action.into()).await?;
        }
        Command::Keys { command } => match command {
            KeyCommand::List => {
                for key in client.list_api_keys().await? {
                    println!("{}\t{}", key.id, key.name);
                }
            }
            KeyCommand::Create { name } => {
                let key = client.create_api_key(&name).await?;
                println!("{}", key.key);
            }
            KeyCommand::Revoke { id } => {
                client.revoke_api_key(id).await?;
            }
        },
    }

    Ok(())
}

fn load_config_file() -> Option<FileConfig> {
    let dirs = ProjectDirs::from("", "", "remote-pi")?;
    let path: PathBuf = dirs.config_dir().join("config.toml");
    let raw = std::fs::read_to_string(path).ok()?;
    toml::from_str(&raw).ok()
}
