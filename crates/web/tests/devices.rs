mod common;

use serde_json::json;

use common::TestApp;

#[tokio::test]
async fn device_crud_and_filters_work() {
    let app = TestApp::spawn().await;
    let device = app
        .add_and_register_device("serial:device-a", Some("device-a"))
        .await;

    let listed = app
        .client()
        .get(format!("{}/api/devices?tag.board=device-a", app.base_url()))
        .send()
        .await
        .unwrap()
        .json::<Vec<remote_pi_web::models::DeviceDto>>()
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, device.id);

    let updated = app
        .client()
        .put(format!("{}/api/devices/{}", app.base_url(), device.id))
        .json(&json!({
            "name": "updated-device",
            "tags": { "board": "updated" }
        }))
        .send()
        .await
        .unwrap();
    assert!(updated.status().is_success());

    let deleted = app
        .client()
        .delete(format!("{}/api/devices/{}", app.base_url(), device.id))
        .send()
        .await
        .unwrap();
    assert_eq!(deleted.status(), reqwest::StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn discovered_devices_are_listed() {
    let app = TestApp::spawn().await;
    app.add_connected_device("serial:discovered", Some("discovered"))
        .await;

    let discovered = app
        .client()
        .get(format!("{}/api/devices/discovered", app.base_url()))
        .send()
        .await
        .unwrap()
        .json::<Vec<remote_pi_web::models::DiscoveredDeviceDto>>()
        .await
        .unwrap();
    assert_eq!(discovered.len(), 1);
    assert_eq!(discovered[0].device_key, "serial:discovered");
}
