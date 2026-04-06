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

#[tokio::test]
async fn dashboard_release_route_refreshes_the_page() {
    let app = TestApp::spawn().await;
    let device = app
        .add_and_register_device("serial:release-ui", Some("release-ui"))
        .await;
    app.reserve_device(device.id).await;

    let response = app
        .client()
        .post(format!("{}/release/{}", app.base_url(), device.id))
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());

    let body = response.text().await.unwrap();
    assert!(body.contains("No active reservations."));

    let reservations = app
        .client()
        .get(format!("{}/api/reservations", app.base_url()))
        .send()
        .await
        .unwrap()
        .json::<Vec<remote_pi_web::models::ReservationDto>>()
        .await
        .unwrap();
    assert!(reservations.is_empty());
}

#[tokio::test]
async fn detail_page_reserve_and_release_routes_refresh_the_page() {
    let app = TestApp::spawn().await;
    let device = app
        .add_and_register_device("serial:detail-release", Some("detail-release"))
        .await;

    let reserve = app
        .client()
        .post(format!("{}/device/{}/reserve", app.base_url(), device.id))
        .send()
        .await
        .unwrap();
    assert!(reserve.status().is_success());
    let reserve_body = reserve.text().await.unwrap();
    assert!(reserve_body.contains(&format!("/device/{}/release", device.id)));
    assert!(reserve_body.contains("window.sendPower=async action=>"));

    let release = app
        .client()
        .post(format!("{}/device/{}/release", app.base_url(), device.id))
        .send()
        .await
        .unwrap();
    assert!(release.status().is_success());
    let release_body = release.text().await.unwrap();
    assert!(release_body.contains(&format!("/device/{}/reserve", device.id)));
    assert!(!release_body.contains("window.sendPower=async action=>"));

    let reservations = app
        .client()
        .get(format!("{}/api/reservations", app.base_url()))
        .send()
        .await
        .unwrap()
        .json::<Vec<remote_pi_web::models::ReservationDto>>()
        .await
        .unwrap();
    assert!(reservations.is_empty());
}
