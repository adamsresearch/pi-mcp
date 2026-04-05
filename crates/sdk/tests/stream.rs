use remote_pi_sdk::{Client, ReserveRequest};
use remote_pi_web::test_support::TestApp;

#[tokio::test]
async fn sdk_stream_echoes_bytes() {
    let app = TestApp::spawn().await;
    let device = app
        .add_and_register_device("serial:stream-board", None)
        .await;
    let api_key = app.create_api_key("stream").await;
    let client = Client::new(app.base_url(), &api_key).unwrap();

    client
        .reserve(ReserveRequest {
            device_id: Some(device.id),
            tags: None,
        })
        .await
        .unwrap();

    let mut stream = client.connect(device.id).await.unwrap();
    stream.write(b"ping").await.unwrap();
    let echoed = stream.read().await.unwrap();
    assert_eq!(&echoed[..], b"ping");
}
