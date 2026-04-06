mod common;

use common::TestApp;

fn first_role_target_id(page: &str) -> String {
    let marker = "/users/";
    let start = page.find(marker).unwrap() + marker.len();
    let rest = &page[start..];
    let end = rest.find("/role").unwrap();
    rest[..end].to_string()
}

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

#[tokio::test]
async fn admins_can_promote_and_demote_existing_users_without_forcing_relogin() {
    let app = TestApp::spawn().await;
    app.create_user_via_ui("alice", "password", false).await;

    let alice_client = app.session_client("alice", "password").await;
    let forbidden = alice_client
        .post(format!("{}/users", app.base_url()))
        .form(&[
            ("username", "bob"),
            ("password", "password"),
            ("is_admin", ""),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(forbidden.status(), reqwest::StatusCode::FORBIDDEN);

    let users_page = app
        .client()
        .get(format!("{}/users", app.base_url()))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let alice_id = first_role_target_id(&users_page);

    let promote = app
        .client()
        .post(format!("{}/users/{}/role", app.base_url(), alice_id))
        .form(&[("is_admin", "true")])
        .send()
        .await
        .unwrap();
    assert!(promote.status().is_success());
    let promote_body = promote.text().await.unwrap();
    assert!(promote_body.contains("(admin)"));
    assert!(promote_body.contains("demote"));

    let allowed = alice_client
        .post(format!("{}/users", app.base_url()))
        .form(&[
            ("username", "bob"),
            ("password", "password"),
            ("is_admin", ""),
        ])
        .send()
        .await
        .unwrap();
    assert!(allowed.status().is_success());

    let demote = app
        .client()
        .post(format!("{}/users/{}/role", app.base_url(), alice_id))
        .form(&[("is_admin", "false")])
        .send()
        .await
        .unwrap();
    assert!(demote.status().is_success());
    let demote_body = demote.text().await.unwrap();
    assert!(!demote_body.contains("(admin)"));
    assert!(demote_body.contains("promote"));

    let forbidden_again = alice_client
        .post(format!("{}/users", app.base_url()))
        .form(&[
            ("username", "carol"),
            ("password", "password"),
            ("is_admin", ""),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(forbidden_again.status(), reqwest::StatusCode::FORBIDDEN);
}
