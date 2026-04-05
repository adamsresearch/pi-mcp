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

#[tokio::test]
async fn device_ui_routes_render_html_and_mutate_state() {
    let app = TestApp::spawn().await;
    let connected = app
        .add_connected_device("serial:ui-device", Some("ui-device"))
        .await;

    let rescan = app
        .client()
        .post(format!("{}/devices/rescan", app.base_url()))
        .send()
        .await
        .unwrap();
    assert!(rescan.status().is_success());
    let rescan_body = rescan.text().await.unwrap();
    assert!(rescan_body.contains("Discovered (unregistered)"));
    assert!(rescan_body.contains("serial:ui-device"));
    assert!(!rescan_body.trim_start().starts_with('['));

    let register = app
        .client()
        .post(format!("{}/devices/register", app.base_url()))
        .form(&[("device_key", "serial:ui-device")])
        .send()
        .await
        .unwrap();
    assert!(register.status().is_success());

    let devices = app
        .client()
        .get(format!("{}/api/devices", app.base_url()))
        .send()
        .await
        .unwrap()
        .json::<Vec<remote_pi_web::models::DeviceDto>>()
        .await
        .unwrap();
    assert_eq!(devices.len(), 1);

    let reserve = app
        .client()
        .post(format!(
            "{}/devices/{}/reserve",
            app.base_url(),
            devices[0].id
        ))
        .send()
        .await
        .unwrap();
    assert!(reserve.status().is_success());

    let reservations = app
        .client()
        .get(format!("{}/api/reservations", app.base_url()))
        .send()
        .await
        .unwrap()
        .json::<Vec<remote_pi_web::models::ReservationDto>>()
        .await
        .unwrap();
    assert_eq!(reservations.len(), 1);
    assert_eq!(reservations[0].device_id, devices[0].id);

    let power = app
        .client()
        .post(format!(
            "{}/devices/{}/power",
            app.base_url(),
            devices[0].id
        ))
        .form(&[("action", "cycle")])
        .send()
        .await
        .unwrap();
    assert!(power.status().is_success());
    assert_eq!(
        app.backend().power_calls().await,
        vec![(connected.device_key, remote_pi_device::PowerAction::Cycle)]
    );
}
