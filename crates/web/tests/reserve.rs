mod common;

use serde_json::json;

use common::TestApp;

#[tokio::test]
async fn reserve_and_release_flow_works() {
    let app = TestApp::spawn().await;
    let device = app
        .add_and_register_device("serial:reserve", Some("reserve"))
        .await;

    let reserve = app
        .client()
        .post(format!("{}/api/reserve", app.base_url()))
        .json(&json!({ "device_id": device.id }))
        .send()
        .await
        .unwrap();
    assert!(reserve.status().is_success());

    let double_reserve = app
        .client()
        .post(format!("{}/api/reserve", app.base_url()))
        .json(&json!({ "device_id": device.id }))
        .send()
        .await
        .unwrap();
    assert_eq!(double_reserve.status(), reqwest::StatusCode::CONFLICT);

    let release = app
        .client()
        .post(format!("{}/api/release/{}", app.base_url(), device.id))
        .send()
        .await
        .unwrap();
    assert_eq!(release.status(), reqwest::StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn reserve_rejects_offline_devices() {
    let app = TestApp::spawn().await;
    let device = app
        .add_and_register_device("serial:offline", Some("offline"))
        .await;
    app.backend().remove_device("serial:offline").await;

    let reserve = app
        .client()
        .post(format!("{}/api/reserve", app.base_url()))
        .json(&json!({ "device_id": device.id }))
        .send()
        .await
        .unwrap();
    assert_eq!(reserve.status(), reqwest::StatusCode::CONFLICT);
}
