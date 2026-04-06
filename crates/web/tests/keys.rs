mod common;

use common::TestApp;

#[tokio::test]
async fn api_keys_can_be_created_via_ui() {
    let app = TestApp::spawn().await;

    let response = app
        .client()
        .post(format!("{}/keys", app.base_url()))
        .form(&[("name", "ui-key")])
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());

    let body = response.text().await.unwrap();
    assert!(body.contains("ui-key"));
    assert!(body.contains("Key created"));
    assert!(body.contains("click to copy"));
    assert!(body.contains("data-copy="));
    assert!(body.contains("hx-swap-oob=\"true\""));
}
