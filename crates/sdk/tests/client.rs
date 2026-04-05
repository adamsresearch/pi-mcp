use std::collections::HashMap;

use remote_pi_device::PowerAction;
use remote_pi_sdk::{Client, ReserveRequest};
use remote_pi_web::test_support::TestApp;

#[tokio::test]
async fn sdk_lists_and_reserves_devices() {
    let app = TestApp::spawn().await;
    let device = app
        .add_and_register_device("serial:sdk-board", Some("sdk-board"))
        .await;
    let api_key = app.create_api_key("sdk").await;
    let client = Client::new(app.base_url(), &api_key).unwrap();

    let devices = client.list_devices(None).await.unwrap();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].id, device.id);

    let reservation = client
        .reserve(ReserveRequest {
            device_id: Some(device.id),
            tags: None,
        })
        .await
        .unwrap();
    assert_eq!(reservation.device_id, device.id);

    let reservations = client.reservations().await.unwrap();
    assert_eq!(reservations.len(), 1);

    client.power(device.id, PowerAction::Cycle).await.unwrap();
    assert_eq!(app.backend().power_calls().await.len(), 1);

    client.release(device.id).await.unwrap();

    let mut tags = HashMap::new();
    tags.insert("board".to_string(), "sdk-board".to_string());
    let tagged = client.list_devices(Some(&tags)).await.unwrap();
    assert_eq!(tagged.len(), 1);
}
