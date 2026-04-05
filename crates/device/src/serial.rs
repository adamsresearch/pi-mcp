use std::path::Path;

use tokio_serial::SerialPortBuilderExt;

use crate::{BoxedAsyncReadWrite, Result};

pub fn open_serial(path: &Path, baud_rate: u32) -> Result<BoxedAsyncReadWrite> {
    let port = tokio_serial::new(path.to_string_lossy(), baud_rate).open_native_async()?;
    Ok(Box::new(port))
}
