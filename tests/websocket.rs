use qubit::Router;
use std::sync::atomic::{AtomicU32, Ordering};

#[qubit::handler(mutation)]
fn increment() -> u32 {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    CALLS.fetch_add(1, Ordering::SeqCst) + 1
}

#[cfg(feature = "workers")]
#[tokio::test]
async fn worker_normalizes_omission_without_executing_invalid_calls() {
    use serde_json::{Value, json};
    // Use independent state: the native transport test can run concurrently.
    #[qubit::handler(mutation)]
    fn next(counter: std::sync::Arc<AtomicU32>) -> u32 {
        counter.fetch_add(1, Ordering::SeqCst) + 1
    }
    let counter = std::sync::Arc::new(AtomicU32::new(0));
    let worker = Router::new()
        .handler(next)
        .as_rpc(counter.clone())
        .into_unary();
    for (params, valid) in [
        (Some(Value::Null), false),
        (None, true),
        (Some(json!([false])), false),
        (Some(json!([])), true),
    ] {
        let before = counter.load(Ordering::SeqCst);
        let mut call = json!({"jsonrpc":"2.0", "id":7, "method":"next"});
        if let Some(params) = params {
            call["params"] = params;
        }
        let reply: Value = serde_json::from_str(&worker.call(&call.to_string()).await).unwrap();
        if valid {
            assert_eq!(reply["result"], before + 1);
        } else {
            assert_eq!(reply["error"]["code"], -32602);
        }
        assert_eq!(counter.load(Ordering::SeqCst), before + u32::from(valid));
    }
}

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
        .handler(increment)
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
