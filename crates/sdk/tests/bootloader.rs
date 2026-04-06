use std::sync::Arc;
use std::time::Duration;

use remote_pi_device::mock::{MockDeviceBackend, SerialHandler};
use remote_pi_sdk::{bootload, BootloaderConfig, Client, ReserveRequest};
use remote_pi_web::test_support::TestApp;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

// Protocol opcodes (must match SDK's bootloader module)
const GET_PROG_INFO: u32 = 0x11112222;
const PUT_PROG_INFO: u32 = 0x33334444;
const GET_CODE: u32 = 0x55556666;
const PUT_CODE: u32 = 0x77778888;
const BOOT_SUCCESS: u32 = 0x9999AAAA;
const BOOT_ERROR: u32 = 0xBBBBCCCC;
const PRINT_STRING: u32 = 0xDDDDEEEE;

/// Read a little-endian u32 from a stream.
async fn read_u32(stream: &mut DuplexStream) -> u32 {
    let mut buf = [0u8; 4];
    stream.read_exact(&mut buf).await.unwrap();
    u32::from_le_bytes(buf)
}

/// Write a little-endian u32 to a stream.
async fn write_u32(stream: &mut DuplexStream, val: u32) {
    stream.write_all(&val.to_le_bytes()).await.unwrap();
}

/// A pi simulator that implements the pi side of the bootloader protocol.
fn pi_simulator() -> SerialHandler {
    Arc::new(|mut stream: DuplexStream| {
        Box::pin(async move {
            // Phase 1: Send GET_PROG_INFO repeatedly until we get a response.
            // In practice, the unix side responds quickly so we send a few.
            for _ in 0..5 {
                write_u32(&mut stream, GET_PROG_INFO).await;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }

            // Phase 2: Read PUT_PROG_INFO + ARMBASE + nbytes + crc32
            let op = read_u32(&mut stream).await;
            assert_eq!(op, PUT_PROG_INFO);
            let arm_base = read_u32(&mut stream).await;
            assert_eq!(arm_base, 0x8000);
            let nbytes = read_u32(&mut stream).await;
            let expected_crc = read_u32(&mut stream).await;

            // Phase 3: Send GET_CODE + crc echo
            write_u32(&mut stream, GET_CODE).await;
            write_u32(&mut stream, expected_crc).await;

            // Phase 4: Read PUT_CODE + code bytes
            let op = read_u32(&mut stream).await;
            assert_eq!(op, PUT_CODE);
            let mut code = vec![0u8; nbytes as usize];
            stream.read_exact(&mut code).await.unwrap();

            // Verify CRC
            let actual_crc = crc32fast::hash(&code);
            assert_eq!(actual_crc, expected_crc);

            // Phase 5: Send BOOT_SUCCESS
            write_u32(&mut stream, BOOT_SUCCESS).await;

            // Post-boot: echo some output
            stream.write_all(b"hello from pi!\n").await.unwrap();

            // Keep the stream alive long enough for the test to read
            tokio::time::sleep(Duration::from_secs(2)).await;
        })
    })
}

/// A pi simulator that sends PRINT_STRING messages during the protocol.
fn pi_simulator_with_prints() -> SerialHandler {
    Arc::new(|mut stream: DuplexStream| {
        Box::pin(async move {
            // Send GET_PROG_INFO
            write_u32(&mut stream, GET_PROG_INFO).await;

            // Read PUT_PROG_INFO + args
            let op = read_u32(&mut stream).await;
            assert_eq!(op, PUT_PROG_INFO);
            let _arm_base = read_u32(&mut stream).await;
            let nbytes = read_u32(&mut stream).await;
            let expected_crc = read_u32(&mut stream).await;

            // Send a boot_putk message before GET_CODE
            write_u32(&mut stream, PRINT_STRING).await;
            stream.write_all(b"checking program info\0").await.unwrap();

            // Send GET_CODE + crc echo
            write_u32(&mut stream, GET_CODE).await;
            write_u32(&mut stream, expected_crc).await;

            // Read PUT_CODE + code bytes
            let op = read_u32(&mut stream).await;
            assert_eq!(op, PUT_CODE);
            let mut code = vec![0u8; nbytes as usize];
            stream.read_exact(&mut code).await.unwrap();

            // Send a boot_putk before BOOT_SUCCESS
            write_u32(&mut stream, PRINT_STRING).await;
            stream.write_all(b"code verified\0").await.unwrap();

            write_u32(&mut stream, BOOT_SUCCESS).await;
            tokio::time::sleep(Duration::from_millis(100)).await;
        })
    })
}

/// A pi simulator that sends BOOT_ERROR after receiving program info.
fn pi_simulator_boot_error() -> SerialHandler {
    Arc::new(|mut stream: DuplexStream| {
        Box::pin(async move {
            write_u32(&mut stream, GET_PROG_INFO).await;

            let op = read_u32(&mut stream).await;
            assert_eq!(op, PUT_PROG_INFO);
            let _arm_base = read_u32(&mut stream).await;
            let _nbytes = read_u32(&mut stream).await;
            let _crc = read_u32(&mut stream).await;

            write_u32(&mut stream, BOOT_ERROR).await;
            tokio::time::sleep(Duration::from_millis(100)).await;
        })
    })
}

/// A pi simulator that echoes the wrong CRC.
fn pi_simulator_bad_crc() -> SerialHandler {
    Arc::new(|mut stream: DuplexStream| {
        Box::pin(async move {
            write_u32(&mut stream, GET_PROG_INFO).await;

            let op = read_u32(&mut stream).await;
            assert_eq!(op, PUT_PROG_INFO);
            let _arm_base = read_u32(&mut stream).await;
            let _nbytes = read_u32(&mut stream).await;
            let expected_crc = read_u32(&mut stream).await;

            // Echo wrong CRC
            write_u32(&mut stream, GET_CODE).await;
            write_u32(&mut stream, expected_crc.wrapping_add(1)).await;
            tokio::time::sleep(Duration::from_millis(100)).await;
        })
    })
}

/// Helper to set up a test app with a custom serial handler, reserve a device,
/// and return the SDK client + device id.
async fn setup(handler: SerialHandler) -> (TestApp, Client, i64) {
    let backend = MockDeviceBackend::default().with_serial_handler(handler);
    let app = TestApp::spawn_with_backend(backend).await;
    let device = app
        .add_and_register_device("serial:boot-board", None)
        .await;
    let api_key = app.create_api_key("bootloader").await;
    let client = Client::new(app.base_url(), &api_key).unwrap();
    client
        .reserve(ReserveRequest {
            device_id: Some(device.id),
            tags: None,
        })
        .await
        .unwrap();
    (app, client, device.id)
}

#[tokio::test]
async fn bootloader_success() {
    let (_app, client, device_id) = setup(pi_simulator()).await;
    let stream = client.connect(device_id).await.unwrap();

    let code = b"this is a test binary payload for the bootloader";
    let config = BootloaderConfig {
        timeout: Duration::from_secs(5),
        ..Default::default()
    };

    let mut result = bootload(stream, code, &config, |_| {}).await.unwrap();

    // Read post-boot output
    let output = result.stream.read().await.unwrap();
    assert_eq!(&output[..], b"hello from pi!\n");
}

#[tokio::test]
async fn bootloader_putk_interleaving() {
    let (_app, client, device_id) = setup(pi_simulator_with_prints()).await;
    let stream = client.connect(device_id).await.unwrap();

    let code = b"another test binary";
    let config = BootloaderConfig {
        timeout: Duration::from_secs(5),
        ..Default::default()
    };

    let mut prints = Vec::new();
    let _result = bootload(stream, code, &config, |msg| {
        prints.push(String::from_utf8_lossy(msg).to_string());
    })
    .await
    .unwrap();

    assert_eq!(prints.len(), 2);
    assert_eq!(prints[0], "checking program info");
    assert_eq!(prints[1], "code verified");
}

#[tokio::test]
async fn bootloader_boot_error() {
    let (_app, client, device_id) = setup(pi_simulator_boot_error()).await;
    let stream = client.connect(device_id).await.unwrap();

    let code = b"some code";
    let config = BootloaderConfig {
        timeout: Duration::from_secs(5),
        ..Default::default()
    };

    let err = bootload(stream, code, &config, |_| {}).await.unwrap_err();
    assert!(
        err.to_string().contains("rejected"),
        "expected 'rejected' error, got: {err}"
    );
}

#[tokio::test]
async fn bootloader_crc_mismatch() {
    let (_app, client, device_id) = setup(pi_simulator_bad_crc()).await;
    let stream = client.connect(device_id).await.unwrap();

    let code = b"some code";
    let config = BootloaderConfig {
        timeout: Duration::from_secs(5),
        ..Default::default()
    };

    let err = bootload(stream, code, &config, |_| {}).await.unwrap_err();
    assert!(
        err.to_string().contains("CRC mismatch"),
        "expected CRC mismatch error, got: {err}"
    );
}

#[tokio::test]
async fn bootloader_timeout() {
    // Use default echo backend — no GET_PROG_INFO will be sent
    let app = TestApp::spawn().await;
    let device = app
        .add_and_register_device("serial:timeout-board", None)
        .await;
    let api_key = app.create_api_key("timeout").await;
    let client = Client::new(app.base_url(), &api_key).unwrap();
    client
        .reserve(ReserveRequest {
            device_id: Some(device.id),
            tags: None,
        })
        .await
        .unwrap();

    let stream = client.connect(device.id).await.unwrap();
    let config = BootloaderConfig {
        timeout: Duration::from_millis(500),
        ..Default::default()
    };

    let err = bootload(stream, b"code", &config, |_| {}).await.unwrap_err();
    assert!(
        err.to_string().contains("timeout"),
        "expected timeout error, got: {err}"
    );
}

#[tokio::test]
async fn bootloader_garbage_before_get_prog_info() {
    // Pi simulator that sends garbage bytes before GET_PROG_INFO
    let handler: SerialHandler = Arc::new(|mut stream: DuplexStream| {
        Box::pin(async move {
            // Send garbage bytes
            stream.write_all(b"garbage\xDE\xAD\xBE\xEF").await.unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;

            // Now send valid GET_PROG_INFO
            write_u32(&mut stream, GET_PROG_INFO).await;

            // Standard protocol from here
            let op = read_u32(&mut stream).await;
            assert_eq!(op, PUT_PROG_INFO);
            let _arm_base = read_u32(&mut stream).await;
            let nbytes = read_u32(&mut stream).await;
            let expected_crc = read_u32(&mut stream).await;

            write_u32(&mut stream, GET_CODE).await;
            write_u32(&mut stream, expected_crc).await;

            let op = read_u32(&mut stream).await;
            assert_eq!(op, PUT_CODE);
            let mut code = vec![0u8; nbytes as usize];
            stream.read_exact(&mut code).await.unwrap();

            write_u32(&mut stream, BOOT_SUCCESS).await;
            tokio::time::sleep(Duration::from_millis(100)).await;
        })
    });

    let (_app, client, device_id) = setup(handler).await;
    let stream = client.connect(device_id).await.unwrap();

    let code = b"test binary after garbage";
    let config = BootloaderConfig {
        timeout: Duration::from_secs(5),
        ..Default::default()
    };

    bootload(stream, code, &config, |_| {}).await.unwrap();
}
