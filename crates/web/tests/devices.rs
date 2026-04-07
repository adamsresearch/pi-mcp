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
    assert!(rescan_body.contains("Scanned Tree"));
    assert!(rescan_body.contains("serial:ui-device"));
    assert!(!rescan_body.trim_start().starts_with('['));

    let devices_page = app
        .client()
        .get(format!("{}/devices", app.base_url()))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(devices_page.contains("register-device-modal"));

    let register = app
        .client()
        .post(format!("{}/devices/register", app.base_url()))
        .form(&[
            ("device_key", "serial:ui-device"),
            ("name", "ui device"),
            ("tags_text", "board=ui-device\nsite=lab-a"),
        ])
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
    assert_eq!(devices[0].name.as_deref(), Some("ui device"));
    assert_eq!(
        devices[0].tags.get("board").map(String::as_str),
        Some("ui-device")
    );
    assert_eq!(
        devices[0].tags.get("site").map(String::as_str),
        Some("lab-a")
    );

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

    let devices_page = app
        .client()
        .get(format!("{}/devices", app.base_url()))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(devices_page.contains(&format!("/devices/{}/release", devices[0].id)));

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

#[tokio::test]
async fn detail_page_hides_console_until_device_is_reserved() {
    let app = TestApp::spawn().await;
    let device = app
        .add_and_register_device("serial:detail-ui", Some("detail-ui"))
        .await;

    let before = app
        .client()
        .get(format!("{}/device/{}", app.base_url(), device.id))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(before.contains(&format!("/device/{}/reserve", device.id)));
    assert!(!before.contains("window.sendPower=async action=>"));
    assert!(!before.contains("id=\"terminal\""));

    app.reserve_device(device.id).await;

    let after = app
        .client()
        .get(format!("{}/device/{}", app.base_url(), device.id))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(after.contains(&format!("/device/{}/release", device.id)));
    assert!(after.contains("window.sendPower=async action=>"));
    assert!(after.contains("id=\"terminal\""));
}

#[tokio::test]
async fn reserved_devices_keep_power_on_available_after_they_drop_off_usb() {
    let app = TestApp::spawn().await;
    let device = app
        .add_and_register_device("serial:power-known", Some("power-known"))
        .await;

    let initial_page = app
        .client()
        .get(format!("{}/devices", app.base_url()))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(!initial_page.contains(&format!("/devices/{}/power", device.id)));

    app.reserve_device(device.id).await;

    app.backend().remove_device("serial:power-known").await;

    let offline_page = app
        .client()
        .get(format!("{}/devices", app.base_url()))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(offline_page.contains(&format!("/devices/{}/power", device.id)));
    assert!(offline_page.contains("value=\"on\""));
    assert!(!offline_page.contains("value=\"off\""));

    let power_on = app
        .client()
        .post(format!(
            "{}/api/devices/{}/power",
            app.base_url(),
            device.id
        ))
        .json(&json!({ "action": "on" }))
        .send()
        .await
        .unwrap();
    assert!(power_on.status().is_success());
    assert_eq!(
        app.backend().power_calls().await,
        vec![(
            remote_pi_device::DeviceKey::parse("serial:power-known").unwrap(),
            remote_pi_device::PowerAction::On
        )]
    );
}
