mod common;

use common::TestApp;

#[tokio::test]
async fn login_and_api_key_auth_work() {
    let app = TestApp::spawn().await;
    let api_key = app.create_api_key("primary").await;

    let me = reqwest::Client::new()
        .get(format!("{}/api/me", app.base_url()))
        .bearer_auth(api_key)
        .send()
        .await
        .unwrap();
    assert!(me.status().is_success());
    let body: serde_json::Value = me.json().await.unwrap();
    assert_eq!(body["username"], "admin");
}

#[tokio::test]
async fn logout_clears_session() {
    let app = TestApp::spawn().await;
    let client = app.client();

    let response = client
        .post(format!("{}/api/logout", app.base_url()))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::NO_CONTENT);

    let me = client
        .get(format!("{}/api/me", app.base_url()))
        .send()
        .await
        .unwrap();
    assert_eq!(me.status(), reqwest::StatusCode::UNAUTHORIZED);
}
