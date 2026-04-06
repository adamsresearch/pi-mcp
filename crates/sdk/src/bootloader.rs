use std::time::{Duration, Instant};

use bytes::BytesMut;

use crate::error::{Result, SdkError};
use crate::stream::UartStream;

// Protocol opcodes (little-endian u32)
const GET_PROG_INFO: u32 = 0x11112222;
const PUT_PROG_INFO: u32 = 0x33334444;
const GET_CODE: u32 = 0x55556666;
const PUT_CODE: u32 = 0x77778888;
const BOOT_SUCCESS: u32 = 0x9999AAAA;
const BOOT_ERROR: u32 = 0xBBBBCCCC;
const PRINT_STRING: u32 = 0xDDDDEEEE;

const DEFAULT_ARM_BASE: u32 = 0x8000;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// Configuration for the bootloader protocol.
pub struct BootloaderConfig {
    /// Timeout waiting for the pi to send GET_PROG_INFO.
    pub timeout: Duration,
    /// Base address to load the code at.
    pub arm_base: u32,
}

impl Default for BootloaderConfig {
    fn default() -> Self {
        Self {
            timeout: DEFAULT_TIMEOUT,
            arm_base: DEFAULT_ARM_BASE,
        }
    }
}

/// Result of a successful bootload operation.
#[derive(Debug)]
pub struct BootloadResult {
    /// The stream, ready for interaction with the loaded program.
    pub stream: UartStream,
}

/// Run the bootloader protocol, uploading `code` to the connected pi.
///
/// The `on_print` callback is invoked for `boot_putk` print messages
/// from the pi during the protocol.
///
/// Returns a [`BootloadResult`] containing the stream, which can be
/// used to interact with the loaded program (e.g. read its output).
pub async fn bootload(
    stream: UartStream,
    code: &[u8],
    config: &BootloaderConfig,
    mut on_print: impl FnMut(&[u8]),
) -> Result<BootloadResult> {
    let crc = crc32fast::hash(code);
    let nbytes = code.len() as u32;
    let mut state = BootloaderWire::new(stream);

    // Phase 1: Scan byte-by-byte for GET_PROG_INFO using a sliding window.
    // The unix side may have connected mid-word, so we can't just read
    // 4 bytes and compare — we need to check at every byte offset.
    let deadline = Instant::now() + config.timeout;
    let target = GET_PROG_INFO.to_le_bytes();
    let mut window = [0u8; 4];
    let mut filled = 0usize;

    loop {
        if Instant::now() >= deadline {
            return Err(SdkError::Bootloader(
                "timeout waiting for GET_PROG_INFO".into(),
            ));
        }
        let remaining = deadline.duration_since(Instant::now());
        let byte = match tokio::time::timeout(remaining, state.get_u8()).await {
            Ok(Ok(b)) => b,
            Ok(Err(e)) => return Err(e),
            Err(_) => {
                return Err(SdkError::Bootloader(
                    "timeout waiting for GET_PROG_INFO".into(),
                ))
            }
        };

        if filled < 4 {
            window[filled] = byte;
            filled += 1;
        } else {
            window.rotate_left(1);
            window[3] = byte;
        }
        if filled == 4 && window == target {
            break;
        }
    }

    // Phase 2: Send program info.
    state.put_u32(PUT_PROG_INFO).await?;
    state.put_u32(config.arm_base).await?;
    state.put_u32(nbytes).await?;
    state.put_u32(crc).await?;

    // Phase 3: Wait for GET_CODE, draining any extra GET_PROG_INFO.
    let op = loop {
        let op = state.get_op(&mut on_print).await?;
        if op == BOOT_ERROR {
            return Err(SdkError::Bootloader("pi rejected program info".into()));
        }
        if op != GET_PROG_INFO {
            break op;
        }
        // Drain extra GET_PROG_INFO that the pi sent before it received our reply
    };

    if op != GET_CODE {
        return Err(SdkError::Bootloader(format!(
            "expected GET_CODE (0x{GET_CODE:08X}), got 0x{op:08X}"
        )));
    }

    // Verify the CRC echo
    let echoed_crc = state.get_u32_raw().await?;
    if echoed_crc != crc {
        return Err(SdkError::Bootloader(format!(
            "CRC mismatch: sent 0x{crc:08X}, pi echoed 0x{echoed_crc:08X}"
        )));
    }

    // Phase 4: Send code.
    state.put_u32(PUT_CODE).await?;
    // Send code bytes. We batch them into chunks to avoid sending
    // one WebSocket frame per byte.
    for chunk in code.chunks(4096) {
        state.put_bytes(chunk).await?;
    }

    // Phase 5: Wait for BOOT_SUCCESS.
    let op = state.get_op(&mut on_print).await?;
    if op == BOOT_ERROR {
        return Err(SdkError::Bootloader(
            "pi reported BOOT_ERROR after code transfer".into(),
        ));
    }
    if op != BOOT_SUCCESS {
        return Err(SdkError::Bootloader(format!(
            "expected BOOT_SUCCESS (0x{BOOT_SUCCESS:08X}), got 0x{op:08X}"
        )));
    }

    Ok(BootloadResult {
        stream: state.into_stream(),
    })
}

/// Low-level wire helpers for the bootloader protocol.
struct BootloaderWire {
    stream: UartStream,
    buf: BytesMut,
}

impl BootloaderWire {
    fn new(stream: UartStream) -> Self {
        Self {
            stream,
            buf: BytesMut::new(),
        }
    }

    fn into_stream(mut self) -> UartStream {
        // Preserve any bytes that were read from the WebSocket but not yet
        // consumed by the protocol, so the caller doesn't lose data.
        if !self.buf.is_empty() {
            self.stream
                .push_pending(bytes::Bytes::from(self.buf.freeze()));
        }
        self.stream
    }

    /// Read one byte, filling the buffer from the stream if needed.
    async fn get_u8(&mut self) -> Result<u8> {
        if self.buf.is_empty() {
            let data = self.stream.read().await?;
            self.buf.extend_from_slice(&data);
        }
        Ok(self.buf.split_to(1)[0])
    }

    /// Read a 32-bit little-endian word (no boot_putk handling).
    async fn get_u32_raw(&mut self) -> Result<u32> {
        let b0 = self.get_u8().await? as u32;
        let b1 = self.get_u8().await? as u32;
        let b2 = self.get_u8().await? as u32;
        let b3 = self.get_u8().await? as u32;
        Ok(b0 | (b1 << 8) | (b2 << 16) | (b3 << 24))
    }

    /// Read a 32-bit opcode, handling boot_putk (PRINT_STRING) inline.
    /// If PRINT_STRING is received, reads the null-terminated string,
    /// invokes the callback, and loops to get the next opcode.
    async fn get_op(&mut self, on_print: &mut impl FnMut(&[u8])) -> Result<u32> {
        loop {
            let op = self.get_u32_raw().await?;
            if op == PRINT_STRING {
                let mut string_buf = Vec::new();
                loop {
                    let b = self.get_u8().await?;
                    if b == 0 {
                        break;
                    }
                    string_buf.push(b);
                }
                on_print(&string_buf);
                continue;
            }
            return Ok(op);
        }
    }

    /// Send a 32-bit little-endian word.
    async fn put_u32(&mut self, val: u32) -> Result<()> {
        self.stream.write(&val.to_le_bytes()).await
    }

    /// Send raw bytes.
    async fn put_bytes(&mut self, data: &[u8]) -> Result<()> {
        self.stream.write(data).await
    }
}
