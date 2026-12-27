use super::http::rpc;
use qubit::Router;
use serde_json::{Value, json};
use std::sync::Arc;

#[tokio::test]
async fn websocket_limits_reconnect_and_guard_drain() {
    use std::time::Duration;
    use tokio::{
        net::{TcpListener, TcpStream},
        sync::Notify,
        time::timeout,
    };
    use tokio_util::compat::TokioAsyncReadCompatExt;
    #[derive(Default)]
    struct Gate {
        started: Notify,
        release: Notify,
    }
    #[qubit::handler(mutation)]
    async fn wait(gate: Arc<Gate>) -> u32 {
        gate.started.notify_one();
        gate.release.notified().await;
        42
    }
    #[qubit::handler(subscription)]
    fn idle(_gate: Arc<Gate>) -> impl futures::Stream<Item = u32> {
        futures::stream::pending()
    }
    #[qubit::handler(subscription)]
    async fn events(_gate: Arc<Gate>, n: u32) -> impl futures::Stream<Item = u32> {
        futures::stream::iter([n])
    }
    let gate = Arc::new(Gate::default());
    let (service, handle) = Router::new()
        .handler(wait)
        .handler(idle)
        .handler(events)
        .as_rpc(gate.clone())
        .with_max_connections(2)
        .with_max_ws_in_flight(1)
        .into_service();
    let guard = qubit::ShutdownGuard::new(handle.clone());
    let app = axum::Router::new().fallback_service(service);
    for m in ["idle", "idle_unsub"] {
        let batch = json!([{"jsonrpc":"2.0","method":m}, {"jsonrpc":"2.0","method":m,"id":7}]);
        let (_, replies) = rpc(&app, http::Method::POST, batch).await;
        assert_eq!(replies.as_array().unwrap().len(), 1);
        assert_eq!(replies[0]["error"]["code"], -32601);
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(axum::serve(listener, app.clone()).into_future());
    timeout(Duration::from_secs(5), async {
        let mut previous = Value::Null;
        for id in [1, -2] {
            let socket = TcpStream::connect(addr).await.unwrap().compat();
            let mut client = soketto::handshake::Client::new(socket, "localhost", "/");
            client.handshake().await.unwrap();
            let (mut tx, mut rx) = client.into_builder().finish();
            let mut send = async |msg: Value| {
                tx.send_text(msg.to_string()).await.unwrap();
                tx.flush().await.unwrap();
            };
            let mut recv = async || {
                let mut data = Vec::new();
                rx.receive_data(&mut data).await.unwrap();
                serde_json::from_slice::<Value>(&data).unwrap()
            };
            for method in ["idle", "events"] {
                send(json!({"jsonrpc":"2.0","method":method,"params":["private"],"id":id})).await;
                assert_eq!(
                    recv().await,
                    json!({"jsonrpc":"2.0","id":id,
                    "error":{"code":-32602,"message":"Invalid params"}})
                );
            }
            send(json!({"jsonrpc":"2.0","method":"idle","id":id})).await;
            let ack = recv().await;
            assert_eq!(ack["id"], id);
            assert_ne!(ack["result"], previous);
            previous = ack["result"].clone();
            if id == 1 {
                tx.close().await.unwrap();
                continue;
            }
            send(json!({"jsonrpc":"2.0","method":"wait","id":3})).await;
            gate.started.notified().await;
            send(json!([{"jsonrpc":"2.0","method":"wait","id":-4},
                {"jsonrpc":"2.0","method":"idle_unsub","params":[previous],"id":5}]))
            .await;
            let busy = recv().await;
            assert_eq!(busy[0]["error"]["code"], -32009);
            assert_eq!(busy[0]["id"], -4);
            assert_eq!(busy[1]["result"], true);
            drop(guard);
            gate.release.notify_one();
            assert_eq!(recv().await, json!({"jsonrpc":"2.0","id":3,"result":42}));
            assert!(rx.receive_data(&mut Vec::new()).await.is_err());
            break;
        }
        server.abort();
        drop(app);
        handle.stopped().await;
    })
    .await
    .unwrap();
}
