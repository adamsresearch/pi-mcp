use std::process::{Command, Output};
use std::time::Duration;

use tracing::debug;

use crate::{Error, PowerAction, Result, UsbLocation};

pub const POWER_CYCLE_DELAY: Duration = Duration::from_secs(2);

pub fn power_control(hub_location: &UsbLocation, port: u16, action: PowerAction) -> Result<()> {
    let location_arg = hub_location.to_string();
    let port_arg = port.to_string();
    let action_arg = match action {
        PowerAction::On => "on",
        PowerAction::Off => "off",
        PowerAction::Cycle => "cycle",
    };
    let delay_arg = POWER_CYCLE_DELAY.as_secs().to_string();

    let mut args = vec![
        "--location",
        location_arg.as_str(),
        "--ports",
        port_arg.as_str(),
        "--action",
        action_arg,
        "--nodesc",
    ];
    if action == PowerAction::Cycle {
        args.extend(["--delay", delay_arg.as_str()]);
    }

    let output = run_uhubctl(&args)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(Error::Power(format!(
            "uhubctl failed for {hub_location}:{port}: {}",
            summarize_output(&output)
        )))
    }
}

pub fn supports_per_port_power(hub_location: &UsbLocation) -> Result<bool> {
    let location_arg = hub_location.to_string();
    let output = run_uhubctl(&["--location", &location_arg, "--nodesc"])?;
    Ok(output.status.success())
}

fn run_uhubctl(args: &[&str]) -> Result<Output> {
    debug!(args = ?args, "executing uhubctl");
    let output = Command::new("uhubctl")
        .args(args)
        .output()
        .map_err(Error::Io)?;
    debug!(
        args = ?args,
        status = ?output.status,
        stdout = %String::from_utf8_lossy(&output.stdout),
        stderr = %String::from_utf8_lossy(&output.stderr),
        "uhubctl completed"
    );
    Ok(output)
}

fn summarize_output(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !stderr.is_empty() {
        return stderr;
    }

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !stdout.is_empty() {
        return stdout;
    }

    format!("exit status {}", output.status)
}
