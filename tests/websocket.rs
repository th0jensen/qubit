use qubit::Router;

#[qubit::handler(query)]
fn subtract(_ctx: (), a: i32, b: i32) -> i32 {
    a - b
}

#[qubit::handler(subscription)]
fn sequence(_ctx: (), start: i32) -> impl futures::Stream<Item = i32> {
    futures::stream::iter([start, start - 1])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Node.js 24+ and a built workspace client; see CONTRIBUTING.md"]
async fn websocket_client() {
    let (service, _handle) = Router::new()
        .handler(sequence)
        .handler(subtract)
        .as_rpc(())
        .into_service();
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let app = axum::Router::new().nest_service("/rpc", service);
    tokio::spawn(axum::serve(listener, app).into_future());

    let status = std::process::Command::new("node")
        .args(["--test", "--test-timeout=15000", "tests/websocket.mjs"])
        .env("QUBIT_TEST_URL", format!("ws://{addr}/rpc"))
        .status()
        .unwrap();
    assert!(
        status.success(),
        "WebSocket client test exited with {status}"
    );
}
