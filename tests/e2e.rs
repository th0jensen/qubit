use qubit::{Router, TypeScript};
use serde_json::{Value, json};

#[tokio::test]
async fn unary_decode_errors_are_private_and_do_not_write() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    struct Checked;
    impl<'de> serde::Deserialize<'de> for Checked {
        fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
            match u32::deserialize(de)? {
                7 => Ok(Self),
                _ => Err(serde::de::Error::custom("private validation diagnostic")),
            }
        }
    }
    // RPC registration and argument decoding must not render bindings.
    impl ts_rs::TS for Checked {
        type WithoutGenerics = Self;
        type OptionInnerType = Self;
        fn name(_: &ts_rs::Config) -> String {
            panic!("unexpected TS lookup")
        }
        fn inline(_: &ts_rs::Config) -> String {
            panic!("unexpected TS rendering")
        }
    }
    #[qubit::handler(mutation)]
    fn write(count: Arc<AtomicUsize>, _value: Checked) -> usize {
        count.fetch_add(1, Ordering::SeqCst) + 1
    }
    #[qubit::handler(mutation)]
    async fn save(count: Arc<AtomicUsize>, value: Checked) -> usize {
        write(count, value)
    }
    let count = Arc::new(AtomicUsize::new(0));
    let invalid = jsonrpsee::types::Params::new(Some("[8]"));
    assert_eq!(
        qubit::QubitHandler::<Arc<AtomicUsize>, _>::call(&write, count.clone(), invalid),
        Err(qubit::ErrorCode::InvalidParams)
    );
    let module = Router::new()
        .with_type::<Checked>()
        .handler(write)
        .handler(save)
        .as_rpc(count.clone())
        .into_module();
    for method in ["write", "save"] {
        for params in [json!([]), json!([8]), json!([7, 8]), Value::Null] {
            let req = json!({"jsonrpc":"2.0","id":5,"method":method,"params":params});
            let (reply, _) = module.raw_json_request(&req.to_string(), 1).await.unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(reply.get()).unwrap(),
                json!({"jsonrpc":"2.0","id":5,"error":{"code":-32602,"message":"Invalid params"}})
            );
        }
    }
    assert_eq!(count.load(Ordering::SeqCst), 0);
    assert_eq!(module.call::<_, usize>("save", [7]).await.unwrap(), 1);
}

#[tokio::test]
async fn only_opted_in_errors_leave_the_result_envelope() {
    #[qubit::handler(query)]
    fn read(_ctx: (), id: u32) -> qubit::QubitResult<u32> {
        match id {
            0 => Err(qubit::QubitError::Public("missing".into())),
            1 => Err(std::io::Error::other("private diagnostic"))?,
            _ => Ok(id),
        }
    }
    #[qubit::handler(query)]
    async fn async_read(ctx: (), id: u32) -> qubit::QubitResult<u32> {
        read(ctx, id)
    }
    #[qubit::handler(query)]
    async fn legacy() -> Result<u32, String> {
        Err("missing".into())
    }

    let router = Router::new()
        .handler(read)
        .handler(async_read)
        .handler(legacy);
    let module = router.as_rpc(()).into_module();
    assert_eq!(
        module.call::<_, Value>("legacy", [0; 0]).await.unwrap(),
        json!({"Err":"missing"})
    );
    for method in ["read", "async_read"] {
        assert_eq!(module.call::<_, u32>(method, [9]).await.unwrap(), 9);
        for (id, code, message) in [(0, -32000, "missing"), (1, -32603, "Internal error")] {
            let req = json!({"jsonrpc":"2.0","id":2,"method":method,"params":[id]});
            let (reply, _) = module.raw_json_request(&req.to_string(), 1).await.unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(reply.get()).unwrap()["error"],
                json!({"code":code,"message":message})
            );
        }
    }
    let types = router
        .as_codegen()
        .generate_type(TypeScript::new().without_preamble())
        .unwrap();
    assert!(
        types.contains("read: Query<[id: number], number>"),
        "{types}"
    );
}

#[qubit::handler(query)]
fn cool_handler() -> u32 {
    123
}

#[qubit::handler(query)]
fn even_cool_handler() -> u32 {
    456
}

#[test]
fn nested_extra_types_and_checked_bindings() {
    #[qubit::ts]
    #[derive(serde::Serialize)]
    struct Sample;
    #[qubit::ts]
    #[derive(serde::Serialize)]
    struct History(Vec<Sample>);

    let router = Router::<()>::new().handler(cool_handler).nest(
        "stats",
        Router::new()
            .with_type::<History>()
            .with_type::<History>()
            .handler(even_cool_handler),
    );

    assert_eq!(router.as_rpc(()).into_module().method_names().count(), 2);
    let codegen = router.as_codegen();
    let default = codegen.generate_type(TypeScript::new()).unwrap();
    let checked = codegen
        .generate_type(TypeScript::new().without_ts_nocheck())
        .unwrap();
    assert!(default.contains("// @ts-nocheck"));
    assert_eq!(checked, default.replace("// @ts-nocheck\n", ""));
    assert_eq!(checked.matches("export type Sample =").count(), 1);
    assert_eq!(checked.matches("export type History =").count(), 1);
    assert!(!checked.contains("RpcOutput"));

    #[qubit::handler(query)]
    fn accepts_wide(_ctx: (), n: u64) -> bool {
        n > 0
    }
    let nested = Router::<()>::new()
        .nest("stats", Router::new().handler(accepts_wide))
        .as_codegen()
        .generate_type(TypeScript::new().without_ts_nocheck())
        .unwrap();
    assert!(
        nested
            .lines()
            .any(|line| line.starts_with("import type") && line.contains("RpcOutput"))
    );
}

async fn rpc(app: &axum::Router, method: http::Method, body: impl ToString) -> (u16, Value) {
    use axum::body::{Body, to_bytes};
    use tower::ServiceExt;

    let body = body.to_string();
    let request = if method == http::Method::GET {
        http::Request::get(format!("/?input={}", urlencoding::encode(&body))).body(Body::empty())
    } else {
        http::Request::post("/")
            .header("content-type", "application/json")
            .body(Body::from(body))
    };
    let response = app.clone().oneshot(request.unwrap()).await.unwrap();
    let status = response.status().as_u16();
    let bytes = to_bytes(response.into_body(), 10 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        },
    )
}

#[tokio::test]
async fn native_envelopes_and_get_batches_protect_writes() {
    const GET: http::Method = http::Method::GET;
    const POST: http::Method = http::Method::POST;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    type Count = Arc<AtomicUsize>;
    #[qubit::handler(mutation)]
    fn bump(count: Count) -> usize {
        count.fetch_add(1, Ordering::SeqCst) + 1
    }
    #[qubit::handler(query)]
    fn read(count: Count) -> usize {
        count.load(Ordering::SeqCst)
    }
    #[qubit::handler(query)]
    fn large(_count: Count) -> String {
        "x".repeat(5 * 1024 * 1024)
    }

    let count = Count::default();
    let (service, handle) = Router::new()
        .handler(bump)
        .handler(read)
        .handler(large)
        .as_rpc(count.clone())
        .into_service();
    let guard = qubit::ShutdownGuard::new(handle.clone());
    let app = axum::Router::new().fallback_service(service);
    let write = json!({"jsonrpc":"2.0","method":"bump","id":-4});
    let notify = json!({"jsonrpc":"2.0","method":"bump"});
    let query = json!({"jsonrpc":"2.0","method":"read","id":null});
    let mut invalid = write.clone();
    invalid["params"] = Value::Null;
    let (_, reply) = rpc(&app, POST, invalid).await;
    assert_eq!(reply["id"], -4);
    assert_eq!(reply["error"]["code"], -32602);
    assert_eq!(rpc(&app, GET, &write).await.1["error"]["code"], -32601);
    let (_, batch) = rpc(&app, GET, json!([write, notify, query])).await;
    assert_eq!(batch.as_array().unwrap().len(), 2);
    assert_eq!(batch[0]["error"]["code"], -32601);
    assert_eq!(batch[1], json!({"jsonrpc":"2.0","id":null,"result":0}));
    assert_eq!(
        rpc(&app, POST, &write).await.1,
        json!({"jsonrpc":"2.0","id":-4,"result":1})
    );
    for id in [
        "-0",
        "-9223372036854775808",
        "18446744073709551615",
        r#""-7""#,
        "1.00000000000000001",
        "-9223372036854775809",
    ] {
        let request = format!(r#"{{"jsonrpc":"2.0","method":"bump","id":{id}}}"#);
        let (_, reply) = rpc(&app, POST, request).await;
        match id {
            "-0" => assert_eq!(reply["id"], 0),
            "1.00000000000000001" | "-9223372036854775809" => {
                assert_eq!(reply["error"]["code"], -32600)
            }
            _ => assert_eq!(reply["id"].to_string(), id),
        }
    }
    assert_eq!(rpc(&app, POST, &notify).await, (204, Value::Null));
    assert_eq!(count.load(Ordering::SeqCst), 6);
    let big = json!({"jsonrpc":"2.0","id":1,"method":"large"});
    let (_, reply) = rpc(&app, POST, json!([big, big, write, notify])).await;
    assert_eq!(reply["error"]["code"], -32011);
    assert_eq!(
        rpc(&app, POST, " ".repeat(10 * 1024 * 1024 + 1)).await.0,
        413
    );
    drop(guard);
    assert_eq!(rpc(&app, POST, write).await.0, 503);
    assert_eq!(count.load(Ordering::SeqCst), 8);
    drop(app);
    handle.stopped().await;
}

#[tokio::test]
async fn websocket_limits_reconnect_and_guard_drain() {
    use std::{sync::Arc, time::Duration};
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

#[tokio::test]
#[ignore = "requires Node and a built packages/client"]
async fn native_client_lifecycle() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static WRITES: AtomicUsize = AtomicUsize::new(0);

    #[qubit::handler(subscription)]
    fn events(_ctx: (), n: u32) -> impl futures::Stream<Item = Option<u32>> {
        futures::stream::iter([None, Some(n)])
    }
    #[qubit::handler(query)]
    fn empty() {}

    #[qubit::handler(query, name = "item.lookup")]
    fn lookup(_ctx: (), name: String) -> String {
        name
    }
    #[qubit::handler(mutation)]
    async fn subtract(_ctx: (), a: i32, b: i32) -> i32 {
        a - b
    }
    #[qubit::handler(query)]
    fn echo(_ctx: (), n: i128) -> i128 {
        n
    }
    #[qubit::handler(query)]
    fn scores() -> (
        Vec<u32>,
        (f64, u64),
        std::collections::BTreeMap<String, u32>,
    ) {
        (vec![], (0.5, 7), Default::default())
    }
    #[qubit::handler(mutation)]
    fn save(_ctx: (), n: u128, size: usize, ratio: f64) -> (u128, usize, f64) {
        WRITES.fetch_add(1, Ordering::SeqCst);
        (n, size, ratio)
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    struct Sample {
        id: u64,
        pair: (usize, String),
    }
    #[qubit::handler(subscription)]
    fn samples(_ctx: (), n: u64) -> impl futures::Stream<Item = Vec<Sample>> {
        futures::stream::iter([vec![Sample {
            id: n,
            pair: (7, n.to_string()),
        }]])
    }
    let router = Router::new()
        .handler(echo)
        .handler(scores)
        .handler(save)
        .handler(samples)
        .handler(events)
        .handler(empty)
        .nest("catalog", Router::new().handler(lookup).handler(subtract));
    let bindings = router
        .as_codegen()
        .generate_type(TypeScript::new().without_ts_nocheck())
        .unwrap();
    let consumer = r#"
import { build_client, http, with_signal } from '@qubit-rs/client';
const api = build_client<QubitServer>(http('/'));
const item: Promise<string> = api.catalog['item.lookup'].query('book');
// @ts-expect-error The dot belongs to the handler name.
api.catalog.item.lookup.query('book');
type Wide = number | bigint;
const scores: Promise<[number[], [number, Wide], Record<string, number>]> = api.scores.query();
// @ts-expect-error The nested u64 may be a small number.
const alwaysBig: Promise<[number[], [number, bigint], Record<string, number>]> = api.scores.query();
const echo: Promise<Wide> = api.echo.query(7, with_signal(new AbortController().signal));
// @ts-expect-error Small integer replies can be numbers.
const exact: Promise<bigint> = api.echo.query(7n);
// @ts-expect-error Large integer replies can be bigints.
const narrow: Promise<number> = api.echo.query(7n);
const saved: Promise<[Wide, Wide, Wide]> = api.save.mutate(7n, 1n, 0.5);
// @ts-expect-error Direct floats stay number.
api.save.mutate(7, 1, 1n);
api.samples.subscribe(9n, rows => {
  const pair: [Wide, string] = rows[0].pair;
  // @ts-expect-error A stream item follows the same safe integer rule.
  const n: bigint = rows[0].id;
  // @ts-expect-error Nested pointer-sized integers can also be large.
  const size: number = rows[0].pair[0];
});
type Tree = bigint | Tree[];
const tree: RpcOutput<Tree> = [[7, 8n]];
const mixed: RpcOutput<[number, bigint]> = [0.5, 7];
const sizes: RpcOutput<number, true> = 1n;
"#;
    let file = "packages/client/dist/consumer.mts";
    std::fs::write(file, bindings + consumer).unwrap();
    let check = std::process::Command::new("packages/client/node_modules/.bin/tsc")
        .args([
            "--strict", "--noEmit", "--target", "ES2022", "--module", "NodeNext", file,
        ])
        .status()
        .unwrap();
    std::fs::remove_file(file).unwrap();
    assert!(check.success());
    let (service, handle) = router.as_rpc(()).into_service();
    let _guard = qubit::ShutdownGuard::new(handle);
    let app = axum::Router::new()
        .nest("/plain", router.as_plain_http(()))
        .fallback_service(service);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(axum::serve(listener, app).into_future());
    let status = tokio::task::spawn_blocking(move || {
        std::process::Command::new("node")
            .arg("packages/client/test/native.mjs")
            .arg(format!("ws://{addr}"))
            .status()
            .unwrap()
    })
    .await
    .unwrap();
    server.abort();
    assert!(status.success());
    assert_eq!(WRITES.load(Ordering::SeqCst), 3);
}
