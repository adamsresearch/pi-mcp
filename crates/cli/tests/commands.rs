use std::process::Stdio;

use remote_pi_web::test_support::TestApp;

#[tokio::test]
async fn cli_list_and_reserve_commands_work() {
    let app = TestApp::spawn().await;
    let device = app
        .add_and_register_device("serial:cli-board", Some("cli"))
        .await;
    let api_key = app.create_api_key("cli").await;

    let list = tokio::process::Command::new(env!("CARGO_BIN_EXE_remote-pi-cli"))
        .arg("--server")
        .arg(app.base_url())
        .arg("--key")
        .arg(&api_key)
        .arg("list")
        .output()
        .await
        .unwrap();
    assert!(String::from_utf8_lossy(&list.stdout).contains("cli"));

    let reserve = tokio::process::Command::new(env!("CARGO_BIN_EXE_remote-pi-cli"))
        .arg("--server")
        .arg(app.base_url())
        .arg("--key")
        .arg(&api_key)
        .arg("reserve")
        .arg("--id")
        .arg(device.id.to_string())
        .output()
        .await
        .unwrap();
    assert!(String::from_utf8_lossy(&reserve.stdout).contains(&device.id.to_string()));

    let release = tokio::process::Command::new(env!("CARGO_BIN_EXE_remote-pi-cli"))
        .arg("--server")
        .arg(app.base_url())
        .arg("--key")
        .arg(&api_key)
        .arg("release")
        .arg(device.id.to_string())
        .output()
        .await
        .unwrap();
    assert!(release.status.success());
}

#[tokio::test]
async fn cli_connect_establishes_stream() {
    let app = TestApp::spawn().await;
    let device = app
        .add_and_register_device("serial:cli-stream", Some("cli-stream"))
        .await;
    let api_key = app.create_api_key("cli-stream").await;
    app.reserve_device(device.id).await;

    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_remote-pi-cli"))
        .arg("--server")
        .arg(app.base_url())
        .arg("--key")
        .arg(&api_key)
        .arg("connect")
        .arg(device.id.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    use tokio::io::AsyncWriteExt;
    stdin.write_all(b"hello").await.unwrap();
    drop(stdin);

    let output = child.wait_with_output().await.unwrap();
    assert!(String::from_utf8_lossy(&output.stdout).contains("hello"));
}
