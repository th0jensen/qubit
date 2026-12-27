use qubit::Router;
use std::sync::atomic::{AtomicU32, Ordering};

#[path = "../examples/workers/src/events.rs"]
mod events;

#[tokio::test]
async fn native_websocket_handshake_requires_get_and_a_valid_nonce() {
    use axum::{
        body::Body,
        http::{Request, header},
    };
    use tower::ServiceExt;

    let (service, _handle) = Router::new().as_rpc(()).into_service();
    let app = axum::Router::new().fallback_service(service);
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    for (method, keys, version, expected) in [
        ("GET", vec![key], "13", 101),
        ("GET", vec!["short"], "13", 400),
        ("GET", vec!["!!!!!!!!!!!!!!!!!!!!!!!!"], "13", 400),
        ("GET", vec!["AAAAAAAAAAAAAAAAAAAAAAAA"], "13", 400),
        ("GET", vec![], "13", 400),
        ("GET", vec![key, key], "13", 400),
        ("GET", vec![key], "12", 400),
        ("POST", vec![key], "13", 405),
    ] {
        let mut request = Request::builder()
            .method(method)
            .header(header::CONNECTION, "keep-alive, Upgrade")
            .header(header::UPGRADE, "websocket")
            .header(header::SEC_WEBSOCKET_VERSION, version);
        for key in keys {
            request = request.header(header::SEC_WEBSOCKET_KEY, key);
        }
        let reply = app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(reply.status(), expected);
        if expected == 101 {
            assert_eq!(
                reply.headers()[header::SEC_WEBSOCKET_ACCEPT],
                "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
            );
        } else {
            assert!(!reply.headers().contains_key(header::SEC_WEBSOCKET_ACCEPT));
            if expected == 405 {
                assert_eq!(reply.headers()[header::ALLOW], "GET");
            }
        }
    }
}

enum End {
    Unsubscribe,
    UnsubscribeNotification,
    UnsubscribeBatch,
    Disconnect,
    Shutdown,
    Complete,
}

#[rstest::rstest]
#[case::unsubscribe(false, End::Unsubscribe)]
#[case::unsubscribe_notification(true, End::UnsubscribeNotification)]
#[case::unsubscribe_batch(false, End::UnsubscribeBatch)]
#[case::disconnect(false, End::Disconnect)]
#[case::shutdown(false, End::Shutdown)]
#[case::unsubscribe_during_setup(true, End::Unsubscribe)]
#[case::disconnect_during_setup(true, End::Disconnect)]
#[case::shutdown_during_setup(true, End::Shutdown)]
#[case::complete(false, End::Complete)]
#[timeout(std::time::Duration::from_secs(5))]
#[tokio::test]
async fn native_subscription_lifetime(#[case] setup: bool, #[case] end: End) {
    use futures::{StreamExt, stream};
    use serde_json::{Value, json};
    use std::{sync::Arc, time::Duration};
    use tokio::sync::{Notify, Semaphore};
    use tokio_util::compat::TokioAsyncReadCompatExt;

    #[derive(Clone)]
    struct State {
        permits: Arc<Semaphore>,
        started: Arc<Notify>,
        finish: Arc<Notify>,
    }
    #[qubit::handler(subscription)]
    async fn idle(state: State, setup: bool) -> impl futures::Stream<Item = u32> {
        let producer = state.permits.try_acquire_owned().unwrap();
        state.started.notify_one();
        if setup {
            std::future::pending::<()>().await;
        }
        stream::iter([7]).chain(stream::once(async move {
            let _producer = producer;
            state.finish.notified().await;
            9
        }))
    }

    let state = State {
        permits: Arc::new(Semaphore::new(1)),
        started: Arc::new(Notify::new()),
        finish: Arc::new(Notify::new()),
    };
    let (service, handle) = Router::new()
        .handler(idle)
        .as_rpc(state.clone())
        .into_service();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(
        axum::serve(listener, axum::Router::new().fallback_service(service)).into_future(),
    );
    let host = addr.to_string();
    let socket = tokio::net::TcpStream::connect(addr).await.unwrap();
    let mut client = soketto::handshake::Client::new(socket.compat(), &host, "/");
    client.handshake().await.unwrap();
    let (mut tx, mut rx) = client.into_builder().finish();
    let mut receive = async || {
        let mut buf = vec![];
        rx.receive_data(&mut buf).await.unwrap();
        serde_json::from_slice::<Value>(&buf).unwrap()
    };
    tx.send_text(&json!({"jsonrpc":"2.0","method":"idle","params":[setup],"id":1}).to_string())
        .await
        .unwrap();
    tx.flush().await.unwrap();
    let id = receive().await["result"].as_u64().unwrap();
    state.started.notified().await;
    if !setup {
        assert_eq!(receive().await["params"]["result"], 7);
    }
    assert_eq!(state.permits.available_permits(), 0);
    match end {
        End::Unsubscribe => {
            tx.send_text(
                &json!({"jsonrpc":"2.0","method":"idle_unsub","params":[id],"id":2}).to_string(),
            )
            .await
            .unwrap();
            tx.flush().await.unwrap();
            assert_eq!(receive().await["result"], true);
        }
        End::UnsubscribeNotification | End::UnsubscribeBatch => {
            let notice = json!({"jsonrpc":"2.0","method":"idle_unsub","params":[id]});
            let mut call = notice.clone();
            call["id"] = json!(null);
            let reply = json!({"jsonrpc":"2.0","id":null,"result":false});
            if matches!(end, End::UnsubscribeNotification) {
                tx.send_text(&notice.to_string()).await.unwrap();
                tx.flush().await.unwrap();
                // Separate frames can race. The notification alone must release the producer.
                drop(
                    tokio::time::timeout(Duration::from_secs(1), state.permits.acquire())
                        .await
                        .expect("notification left setup running")
                        .unwrap(),
                );
                tx.send_text(&call.to_string()).await.unwrap();
                tx.flush().await.unwrap();
                assert_eq!(receive().await, reply);
            } else {
                let mut second = call.clone();
                second["id"] = json!(3);
                tx.send_text(&json!([notice, call, second]).to_string())
                    .await
                    .unwrap();
                tx.flush().await.unwrap();
                assert_eq!(
                    receive().await,
                    json!([reply, {"jsonrpc":"2.0","id":3,"result":false}])
                );
            }
        }
        End::Shutdown => {
            server.abort();
            handle.stop().unwrap();
            handle.stopped().await;
            assert_eq!(state.permits.available_permits(), 1);
        }
        End::Disconnect => drop((tx, rx)),
        End::Complete => {
            state.finish.notify_one();
            assert_eq!(receive().await["params"]["result"], 9);
            assert_eq!(
                receive().await["params"]["result"],
                json!({"close_stream":id,"count":2})
            );
        }
    }
    let _released = tokio::time::timeout(Duration::from_secs(1), state.permits.acquire())
        .await
        .expect("producer still holds permit")
        .unwrap();
}

#[tokio::test]
async fn websocket_overload_preserves_ids_and_allows_cleanup() {
    use serde_json::{Value, json};
    use std::{sync::Arc, time::Duration};
    use tokio::sync::Notify;
    use tokio_util::compat::TokioAsyncReadCompatExt;

    #[derive(Default)]
    struct State {
        started: Notify,
        release: Notify,
        calls: AtomicU32,
    }
    #[qubit::handler(query)]
    async fn hold(state: Arc<State>) -> u32 {
        state.started.notify_one();
        state.release.notified().await;
        17
    }
    #[qubit::handler(mutation)]
    fn bump(state: Arc<State>) -> u32 {
        state.calls.fetch_add(1, Ordering::SeqCst) + 1
    }
    #[qubit::handler(subscription)]
    fn idle(_state: Arc<State>) -> impl futures::Stream<Item = u32> {
        futures::stream::pending()
    }

    tokio::time::timeout(Duration::from_secs(5), async {
        let state = Arc::new(State::default());
        let (service, _handle) = Router::new()
            .handler(hold)
            .handler(bump)
            .handler(idle)
            .as_rpc(state.clone())
            .with_max_ws_in_flight(1)
            .into_service();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = axum::Router::new().fallback_service(service);
        let server = tokio::spawn(axum::serve(listener, app).into_future());
        let host = addr.to_string();
        let connect = async || {
            let socket = tokio::net::TcpStream::connect(addr).await.unwrap();
            let mut client = soketto::handshake::Client::new(socket.compat(), &host, "/");
            client.handshake().await.unwrap();
            client.into_builder().finish()
        };
        let (mut tx, mut rx) = connect().await;
        let mut send = async |frame: Value| {
            tx.send_text(&frame.to_string()).await.unwrap();
            tx.flush().await.unwrap();
        };
        let mut receive = async || {
            let mut buf = vec![];
            rx.receive_data(&mut buf).await.unwrap();
            serde_json::from_slice::<Value>(&buf).unwrap()
        };
        send(json!({"jsonrpc":"2.0","method":"idle","id":1})).await;
        let sub = receive().await["result"].as_u64().unwrap();
        send(json!([
            {"jsonrpc":"2.0","method":"hold","id":2},
            {"jsonrpc":"2.0","method":"bump","id":3}
        ]))
        .await;
        state.started.notified().await;
        send(json!({"jsonrpc":"2.0","method":"bump"})).await;
        let request = json!({"jsonrpc":"2.0","method":"bump","id":"busy"});
        send(request.clone()).await;
        let error = receive().await;
        assert_eq!(error["id"], "busy");
        assert_eq!(error["error"]["code"], -32009);
        send(json!([
            {"jsonrpc":"2.0","method":"bump","id":null},
            {"jsonrpc":"2.0","method":"bump"},
            {"jsonrpc":"2.0","method":"idle_unsub","params":[sub],"id":4},
            {"jsonrpc":"2.0","method":"idle","id":-5}
        ]))
        .await;
        let busy = &error["error"];
        assert_eq!(
            receive().await,
            json!([
                {"jsonrpc":"2.0","id":null,"error":busy},
                {"jsonrpc":"2.0","id":4,"result":true},
                {"jsonrpc":"2.0","id":-5,"error":busy}
            ])
        );
        assert_eq!(state.calls.load(Ordering::SeqCst), 0);
        let (mut other_tx, mut other_rx) = connect().await;
        other_tx.send_text(&request.to_string()).await.unwrap();
        other_tx.flush().await.unwrap();
        let mut buf = vec![];
        other_rx.receive_data(&mut buf).await.unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&buf).unwrap()["result"], 1);
        state.release.notify_one();
        assert_eq!(
            receive().await,
            json!([
                {"jsonrpc":"2.0","id":2,"result":17},
                {"jsonrpc":"2.0","id":3,"result":2}
            ])
        );
        send(request).await;
        assert_eq!(receive().await["result"], 3);
        server.abort();
    })
    .await
    .unwrap();
}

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
#[case::manual(false, false)]
#[case::guard(true, false)]
#[case::manual_disconnect(false, true)]
#[case::guard_disconnect(true, true)]
#[tokio::test]
async fn stopped_waits_for_the_final_websocket_to_drain(
    #[case] guarded: bool,
    #[case] disconnect: bool,
) {
    use futures::FutureExt;
    use std::{sync::Arc, time::Duration};
    use tokio::{sync::Notify, time::timeout};
    use tokio_util::compat::TokioAsyncReadCompatExt;

    #[qubit::handler(query)]
    async fn held(gate: Arc<(Notify, Notify, Notify)>) -> u32 {
        gate.0.notify_one();
        gate.1.notified().await;
        gate.2.notify_one();
        31
    }

    timeout(Duration::from_secs(5), async {
        let gate = Arc::new((Notify::new(), Notify::new(), Notify::new()));
        let (service, handle) = Router::new()
            .handler(held)
            .as_rpc(gate.clone())
            .with_max_ws_in_flight(1)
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
        let (mut tx, rx) = client.into_builder().finish();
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
        let peer = (!disconnect).then_some((tx, rx));
        assert!(
            timeout(Duration::from_millis(100), handle.clone().stopped())
                .await
                .is_err()
        );
        gate.1.notify_one();
        if let Some((_tx, mut rx)) = peer {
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
        }
        handle.stopped().await;
        assert!(gate.2.notified().now_or_never().is_some());
    })
    .await
    .unwrap();
}

static CALLS: AtomicU32 = AtomicU32::new(0);

#[qubit::handler(query)]
fn current_count() -> u32 {
    CALLS.load(Ordering::SeqCst)
}

#[qubit::handler(mutation)]
fn increment() -> u32 {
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

#[derive(Clone, qubit::ts_rs::TS)]
struct Reading(u8);

impl serde::Serialize for Reading {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0 == 0 {
            return Err(serde::ser::Error::custom("private sensor failure"));
        }
        serializer.serialize_u8(self.0)
    }
}

#[qubit::handler(subscription)]
fn readings(_ctx: ()) -> impl futures::Stream<Item = Reading> {
    futures::stream::iter([Reading(7), Reading(0), Reading(9)])
}

#[qubit::handler(subscription)]
fn measurements() -> impl futures::Stream<Item = Vec<Option<f64>>> {
    futures::stream::iter([vec![None, Some(3.5)], vec![Some(f64::NAN)], vec![Some(9.0)]])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Node.js 24+ and a built workspace client; see CONTRIBUTING.md"]
async fn websocket_client() {
    static BATCH_LOG: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

    #[qubit::handler(mutation)]
    fn record(_ctx: (), value: u32) {
        BATCH_LOG.lock().unwrap().push(value);
    }

    #[qubit::handler(query)]
    fn large(_ctx: (), value: u32) -> String {
        BATCH_LOG.lock().unwrap().push(value);
        "x".repeat(6 * 1024 * 1024)
    }

    #[qubit::handler(query)]
    fn batch_log() -> Vec<u32> {
        BATCH_LOG.lock().unwrap().clone()
    }

    let (service, _handle) = Router::new()
        .handler(record)
        .handler(large)
        .handler(batch_log)
        .handler(increment)
        .handler(current_count)
        .handler(sequence)
        .handler(events::events)
        .handler(readings)
        .handler(measurements)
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
