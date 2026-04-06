mod common;

use common::TestApp;

#[tokio::test]
async fn reconciliation_marks_online_offline_and_discovered() {
    let app = TestApp::spawn().await;
    let online = app
        .add_and_register_device("serial:online", Some("online"))
        .await;
    app.add_connected_device("serial:new", Some("new")).await;
    app.backend().remove_device("serial:online").await;

    let devices = app
        .client()
        .get(format!("{}/api/devices", app.base_url()))
        .send()
        .await
        .unwrap()
        .json::<Vec<remote_pi_web::models::DeviceDto>>()
        .await
        .unwrap();
    assert_eq!(devices[0].id, online.id);
    assert_eq!(
        devices[0].state,
        remote_pi_web::models::DeviceState::Offline
    );

    let discovered = app
        .client()
        .get(format!("{}/api/devices/discovered", app.base_url()))
        .send()
        .await
        .unwrap()
        .json::<Vec<remote_pi_web::models::DiscoveredDeviceDto>>()
        .await
        .unwrap();
    assert_eq!(discovered[0].device_key, "serial:new");
}
