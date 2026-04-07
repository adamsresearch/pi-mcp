//! Hardware integration tests via the Rust SDK.
//!
//! Connects to a running remote-pi server, bootloads `echo.img` onto a
//! real Pi, verifies echo, power-cycles, and repeats.
//!
//! ```sh
//! REMOTE_PI_TEST_URL=http://localhost:3000 \
//! REMOTE_PI_TEST_KEY=rp_... \
//! REMOTE_PI_TEST_DEVICE_ID=1 \
//!   cargo test -p integration-tests -- --nocapture
//! ```

use std::time::{Duration, Instant};

use remote_pi_device::PowerAction;
use remote_pi_sdk::bootloader::{bootload, BootloaderConfig};
use remote_pi_sdk::models::{DeviceState, ReserveRequest};
use remote_pi_sdk::Client;

const ECHO_IMG: &[u8] = include_bytes!("../../echo.img");

struct TestEnv {
    client: Client,
    device_id: i64,
}

impl TestEnv {
    fn from_env() -> Option<Self> {
        let url = std::env::var("REMOTE_PI_TEST_URL").ok()?;
        let key = std::env::var("REMOTE_PI_TEST_KEY").ok()?;
        let device_id: i64 = std::env::var("REMOTE_PI_TEST_DEVICE_ID").ok()?.parse().ok()?;
        let client = Client::new(&url, &key).expect("invalid REMOTE_PI_TEST_URL");
        Some(Self { client, device_id })
    }

    async fn wait_present(&self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        loop {
            let devices = self.client.list_devices(None).await.unwrap();
            if devices
                .iter()
                .any(|d| {
                    d.id == self.device_id
                        && matches!(d.state, DeviceState::Online | DeviceState::Reserved)
                })
            {
                return;
            }
            if Instant::now() > deadline {
                panic!(
                    "device {} did not come back online within {timeout:?}",
                    self.device_id
                );
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    async fn cycle_and_wait(&self, timeout: Duration) {
        self.client
            .power(self.device_id, PowerAction::Cycle)
            .await
            .unwrap();
        self.wait_present(timeout).await;
    }
}

#[tokio::test]
async fn sdk_bootload_echo_and_power_cycle() {
    let Some(env) = TestEnv::from_env() else {
        eprintln!(
            "skipping: set REMOTE_PI_TEST_URL, REMOTE_PI_TEST_KEY, \
             and REMOTE_PI_TEST_DEVICE_ID to run hardware tests"
        );
        return;
    };

    // Reserve.
    env.client
        .reserve(ReserveRequest {
            device_id: Some(env.device_id),
            tags: None,
        })
        .await
        .unwrap();

    // Start from a fresh boot state before the first bootload attempt.
    env.cycle_and_wait(Duration::from_secs(15)).await;

    // Connect, bootload, and echo.
    let stream = env.client.connect(env.device_id).await.unwrap();
    let result = bootload(stream, ECHO_IMG, &BootloaderConfig::default(), |msg| {
        eprintln!("[boot] {}", String::from_utf8_lossy(msg));
    })
    .await
    .unwrap();
    let mut stream = result.stream;
    // BOOT_SUCCESS arrives before the loaded image has necessarily reinitialized UART.
    tokio::time::sleep(Duration::from_secs(1)).await;

    let payload = b"hello from rust sdk\n";
    stream.write(payload).await.unwrap();
    let echo = tokio::time::timeout(Duration::from_secs(2), stream.read())
        .await
        .expect("echo timed out")
        .unwrap();
    assert_eq!(&echo[..], payload);
    drop(stream);

    // Power cycle.
    env.cycle_and_wait(Duration::from_secs(15)).await;

    // Bootload and echo again after power cycle.
    let stream = env.client.connect(env.device_id).await.unwrap();
    let result = bootload(stream, ECHO_IMG, &BootloaderConfig::default(), |_| {})
        .await
        .unwrap();
    let mut stream = result.stream;
    // Give the freshly loaded image time to reach its echo loop before sending data.
    tokio::time::sleep(Duration::from_secs(1)).await;

    let payload = b"post-cycle ping\n";
    stream.write(payload).await.unwrap();
    let echo = tokio::time::timeout(Duration::from_secs(2), stream.read())
        .await
        .expect("echo timed out after power cycle")
        .unwrap();
    assert_eq!(&echo[..], payload);
    drop(stream);

    // Release.
    env.client.release(env.device_id).await.unwrap();
}
