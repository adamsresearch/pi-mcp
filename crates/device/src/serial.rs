use std::path::Path;

use tokio_serial::SerialPortBuilderExt;
use tracing::debug;

use crate::{BoxedAsyncReadWrite, Result};

pub fn open_serial(path: &Path, baud_rate: u32) -> Result<BoxedAsyncReadWrite> {
    debug!(tty_path = %path.display(), baud_rate, "opening tty device");
    let port = tokio_serial::new(path.to_string_lossy(), baud_rate).open_native_async()?;
    debug!(tty_path = %path.display(), baud_rate, "opened tty device");
    Ok(Box::new(port))
}
