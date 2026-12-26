use qubit::Router;
use std::sync::atomic::{AtomicU32, Ordering};

#[tokio::test]
async fn websocket_holds_a_shared_connection_slot_until_disconnect() {
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use std::time::Duration;
    use tokio_util::compat::TokioAsyncReadCompatExt;
    use tower::ServiceExt;

    let (service, _handle) = Router::new()
        .as_rpc(())
        .with_max_connections(1)
        .into_service();
    let app = axum::Router::new().fallback_service(service);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(axum::serve(listener, app.clone()).into_future());
    let socket = tokio::net::TcpStream::connect(addr).await.unwrap();
    let host = addr.to_string();
    let mut client = soketto::handshake::Client::new(socket.compat(), &host, "/");
    assert!(matches!(
        client.handshake().await.unwrap(),
        soketto::handshake::ServerResponse::Accepted { .. }
    ));

    let probe = || {
        app.clone().oneshot(
            Request::post("/")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"jsonrpc":"2.0","id":1,"method":"missing"}"#))
                .unwrap(),
        )
    };
    assert_eq!(
        probe().await.unwrap().status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    drop(client);
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let status = probe().await.unwrap().status();
            if status != StatusCode::TOO_MANY_REQUESTS {
                assert_eq!(status, StatusCode::OK);
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    server.abort();
}

#[test]
fn shutdown_guard_tolerates_an_already_stopped_service() {
    let (service, handle) = Router::new().as_rpc(()).into_service();
    let guard = qubit::ShutdownGuard::new(handle.clone());
    handle.stop().unwrap();
    drop(service);
    assert!(handle.is_stopped());
    drop(guard);
}

#[rstest::rstest]
#[case::manual(false)]
#[case::guard(true)]
#[tokio::test]
async fn stopped_waits_for_the_final_websocket_to_drain(#[case] guarded: bool) {
    use std::{sync::Arc, time::Duration};
    use tokio::{sync::Notify, time::timeout};
    use tokio_util::compat::TokioAsyncReadCompatExt;

    #[qubit::handler(query)]
    async fn held(gate: Arc<(Notify, Notify)>) -> u32 {
        gate.0.notify_one();
        gate.1.notified().await;
        31
    }

    timeout(Duration::from_secs(5), async {
        let gate = Arc::new((Notify::new(), Notify::new()));
        let (service, handle) = Router::new()
            .handler(held)
            .as_rpc(gate.clone())
            .into_service();
        let handle: qubit::ServerHandle = handle;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let guard = guarded.then(|| qubit::ShutdownGuard::new(handle.clone()));
        let spare = service.clone();
        let server = tokio::spawn(async move {
            let _shutdown = guard;
            axum::serve(listener, axum::Router::new().fallback_service(service))
                .await
                .unwrap();
        });
        let socket = tokio::net::TcpStream::connect(addr).await.unwrap();
        let host = addr.to_string();
        let mut client = soketto::handshake::Client::new(socket.compat(), &host, "/");
        assert!(matches!(
            client.handshake().await.unwrap(),
            soketto::handshake::ServerResponse::Accepted { .. }
        ));
        let (mut tx, mut rx) = client.into_builder().finish();
        drop(spare);
        tx.send_text(r#"{"jsonrpc":"2.0","id":1,"method":"held"}"#)
            .await
            .unwrap();
        tx.flush().await.unwrap();
        gate.0.notified().await;
        server.abort();
        assert!(server.await.unwrap_err().is_cancelled());
        if !guarded {
            handle.stop().unwrap();
        }
        assert!(
            timeout(Duration::from_millis(100), handle.clone().stopped())
                .await
                .is_err()
        );
        gate.1.notify_one();
        let mut reply = Vec::new();
        rx.receive_data(&mut reply).await.unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&reply).unwrap()["result"],
            31
        );
        assert!(matches!(
            rx.receive(&mut Vec::new()).await.unwrap(),
            soketto::Incoming::Closed(_)
        ));
        handle.stopped().await;
    })
    .await
    .unwrap();
}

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

    let before = counter.load(Ordering::SeqCst);
    let notice = json!({"jsonrpc":"2.0", "method":"next"});
    let mixed = json!([notice, {"id":null,"jsonrpc":"2.0","method":"next"}, 8,
        {"jsonrpc":"2.0","method":"next","params":null},
        {"id":false,"jsonrpc":"2.0","method":"next"},
        {"id":"last","jsonrpc":"2.0","method":"next"}]);
    let reply: Value = serde_json::from_str(&worker.call(&mixed.to_string()).await).unwrap();
    assert_eq!(reply.as_array().unwrap().len(), 4);
    assert_eq!(
        reply[0],
        json!({"jsonrpc":"2.0","id":null,"result":before+2})
    );
    for entry in [&reply[1], &reply[2]] {
        assert_eq!(entry["error"]["code"], -32600);
    }
    assert_eq!(
        reply[3],
        json!({"jsonrpc":"2.0","id":"last","result":before+3})
    );
    assert_eq!(worker.call(&json!([notice, notice]).to_string()).await, "");
    assert_eq!(worker.call(&notice.to_string()).await, "");
    let malformed = format!("[{notice},");
    let error: Value = serde_json::from_str(&worker.call(&malformed).await).unwrap();
    assert_eq!(error["error"]["code"], -32700);
    assert_eq!(counter.load(Ordering::SeqCst), before + 6);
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
