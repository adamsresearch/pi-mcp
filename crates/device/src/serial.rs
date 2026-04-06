use std::path::Path;

use tokio_serial::SerialPortBuilderExt;
use tracing::debug;

use crate::{BoxedAsyncReadWrite, Result, UartConfig};

pub fn open_serial(path: &Path, config: &UartConfig) -> Result<BoxedAsyncReadWrite> {
    debug!(tty_path = %path.display(), baud_rate = config.baud_rate, "opening tty device");
    let port = tokio_serial::new(path.to_string_lossy(), config.baud_rate).open_native_async()?;
    debug!(tty_path = %path.display(), baud_rate = config.baud_rate, "opened tty device");
    Ok(Box::new(port))
}
