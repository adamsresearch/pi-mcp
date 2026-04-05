mod common;

use common::TestApp;

#[tokio::test]
async fn admin_can_create_users_via_ui() {
    let app = TestApp::spawn().await;
    app.create_user_via_ui("alice", "password", false).await;

    let users_page = app
        .client()
        .get(format!("{}/users", app.base_url()))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(users_page.contains("alice"));
}

#[tokio::test]
async fn non_admin_cannot_create_users() {
    let app = TestApp::spawn().await;
    app.create_user_via_ui("alice", "password", false).await;

    let client = app.session_client("alice", "password").await;

    let response = client
        .post(format!("{}/users", app.base_url()))
        .form(&[
            ("username", "bob"),
            ("password", "password"),
            ("is_admin", ""),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::FORBIDDEN);
}
