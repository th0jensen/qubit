use qubit::Router;
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

pub(super) async fn rpc(
    app: &axum::Router,
    method: http::Method,
    body: impl ToString,
) -> (u16, Value) {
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
