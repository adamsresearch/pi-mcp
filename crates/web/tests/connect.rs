mod common;

use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

use common::TestApp;

#[tokio::test]
async fn websocket_echo_and_power_control_work() {
    let app = TestApp::spawn().await;
    let device = app.add_and_register_device("serial:ws", Some("ws")).await;
    app.reserve_device(device.id).await;
    let api_key = app.create_api_key("ws").await;

    let url = format!(
        "ws://{}/api/devices/{}/connect?token={}",
        app.base_url().trim_start_matches("http://"),
        device.id,
        api_key
    );
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();

    let status = ws.next().await.unwrap().unwrap();
    assert!(matches!(status, Message::Text(_)));

    ws.send(Message::Binary(b"ping".to_vec())).await.unwrap();
    let echo = ws.next().await.unwrap().unwrap();
    assert_eq!(echo.into_data(), b"ping");

    ws.send(Message::Text(
        json!({ "type": "power", "action": "cycle" })
            .to_string()
            .into(),
    ))
    .await
    .unwrap();

    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let calls = app.backend().power_calls().await;
    assert_eq!(calls.len(), 1);
}

#[tokio::test]
async fn websocket_requires_reservation() {
    let app = TestApp::spawn().await;
    let device = app
        .add_and_register_device("serial:ws-auth", Some("ws-auth"))
        .await;
    let api_key = app.create_api_key("ws-auth").await;

    let url = format!(
        "ws://{}/api/devices/{}/connect?token={}",
        app.base_url().trim_start_matches("http://"),
        device.id,
        api_key
    );
    let result = tokio_tungstenite::connect_async(url).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn console_page_power_controls_do_not_depend_on_terminal_init() {
    let app = TestApp::spawn().await;
    let device = app
        .add_and_register_device("serial:console-ui", Some("console-ui"))
        .await;
    app.reserve_device(device.id).await;

    let page = app
        .client()
        .get(format!("{}/device/{}", app.base_url(), device.id))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();

    let send_power_idx = page.find("window.sendPower=async action=>").unwrap();
    let terminal_idx = page.find("const term=new Terminal").unwrap();
    assert!(send_power_idx < terminal_idx);
    assert!(page.contains(&format!("fetch('/api/devices/{}/power'", device.id)));
}
