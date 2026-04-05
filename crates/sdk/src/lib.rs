mod client;
pub mod error;
pub mod models;
pub mod stream;

pub use client::Client;
pub use error::{Result, SdkError};
pub use models::*;
pub use stream::UartStream;
// DeviceState is re-exported via `pub use models::*`
