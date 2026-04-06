use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::Args;

pub const RULE_FILENAME: &str = "99-remote-pi.rules";

#[derive(Debug, Clone, Args)]
pub struct SetupArgs {
    #[arg(long, default_value = "/etc/udev/rules.d")]
    pub rules_dir: PathBuf,
    #[arg(long, default_value = "dialout")]
    pub group: String,
    #[arg(long)]
    pub dry_run: bool,
    #[arg(long)]
    pub skip_reload: bool,
}

pub fn run_setup(args: SetupArgs) -> Result<(), Box<dyn std::error::Error>> {
    let rule = build_udev_rule(&args.group);
    let destination = args.rules_dir.join(RULE_FILENAME);

    if args.dry_run {
        println!("# {}", destination.display());
        print!("{rule}");
        return Ok(());
    }

    install_udev_rule(&args.rules_dir, &rule)?;
    println!("installed {}", destination.display());

    if args.skip_reload {
        println!("reload udev manually with:");
        println!("  udevadm control --reload");
        println!("  udevadm trigger --attr-match=subsystem=usb");
        println!("  udevadm trigger --subsystem-match=tty");
        return Ok(());
    }

    run_udevadm(&["control", "--reload"])?;
    run_udevadm(&["trigger", "--attr-match=subsystem=usb"])?;
    run_udevadm(&["trigger", "--subsystem-match=tty"])?;
    println!("reloaded udev rules");
    Ok(())
}

pub fn build_udev_rule(group: &str) -> String {
    format!(
        "\
# remote-pi host permissions for uhubctl and USB serial boards
SUBSYSTEM==\"usb\", DRIVER==\"hub|usb\", MODE=\"0664\", GROUP=\"{group}\"
SUBSYSTEM==\"usb\", DRIVER==\"hub|usb\", RUN+=\"/bin/sh -c \\\"chown -f root:{group} $sys$devpath/*port*/disable || true\\\"\"
SUBSYSTEM==\"usb\", DRIVER==\"hub|usb\", RUN+=\"/bin/sh -c \\\"chmod -f 660 $sys$devpath/*port*/disable || true\\\"\"
KERNEL==\"ttyUSB[0-9]*\", MODE=\"0660\", GROUP=\"{group}\"
KERNEL==\"ttyACM[0-9]*\", MODE=\"0660\", GROUP=\"{group}\"
KERNEL==\"ttyAMA[0-9]*\", MODE=\"0660\", GROUP=\"{group}\"
"
    )
}

pub fn install_udev_rule(rules_dir: &Path, rule: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(rules_dir)?;
    let destination = rules_dir.join(RULE_FILENAME);
    fs::write(&destination, rule)?;
    Ok(destination)
}

fn run_udevadm(args: &[&str]) -> io::Result<()> {
    let status = Command::new("udevadm").args(args).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Other,
            format!("udevadm {:?} failed with status {status}", args),
        ))
    }
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::{build_udev_rule, install_udev_rule, RULE_FILENAME};

    #[test]
    fn generated_rule_covers_hubs_and_serial_devices() {
        let rule = build_udev_rule("lab");
        assert!(rule.contains("GROUP=\"lab\""));
        assert!(rule.contains("DRIVER==\"hub|usb\""));
        assert!(rule.contains("ttyUSB[0-9]*"));
        assert!(rule.contains("ttyACM[0-9]*"));
        assert!(rule.contains("ttyAMA[0-9]*"));
    }

    #[test]
    fn install_writes_named_rule_file() {
        let dir = tempdir().unwrap();
        let path = install_udev_rule(dir.path(), "test").unwrap();
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some(RULE_FILENAME)
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), "test");
    }
}
