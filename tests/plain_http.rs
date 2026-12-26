use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use qubit::{Extensions, FromRequestExtensions, Router, RpcError};
use serde_json::{Value, json};
use tower::ServiceExt;

struct Prefix(String);

impl FromRequestExtensions<()> for Prefix {
    async fn from_request_extensions(_: (), ext: Extensions) -> Result<Self, RpcError> {
        Ok(Self(ext.get::<String>().unwrap().clone()))
    }
}

#[qubit::handler(query)]
fn lookup(prefix: Prefix, name: String) -> String {
    format!("{}:{name}", prefix.0)
}

#[qubit::handler(mutation)]
fn subtract(_ctx: (), left: u32, right: u32) -> Result<u32, u32> {
    left.checked_sub(right).ok_or(right)
}

#[qubit::handler(subscription)]
fn ticks() -> impl futures::Stream<Item = u32> {
    futures::stream::iter([1])
}

#[tokio::test]
async fn plain_http_preserves_large_json_integers() {
    #[qubit::handler(query)]
    fn large() -> u128 {
        18446744073709551617
    }
    #[qubit::handler(mutation)]
    fn echo(_ctx: (), n: u128) -> u128 {
        n
    }

    let app = Router::new().handler(large).handler(echo).as_plain_http(());
    for (method, path, body) in [
        ("GET", "/large", ""),
        ("POST", "/echo", "[18446744073709551617]"),
    ] {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            to_bytes(res.into_body(), 1024).await.unwrap().as_ref(),
            b"18446744073709551617"
        );
    }
}

#[tokio::test]
#[cfg(feature = "ts-serde-json")]
async fn typed_json_numbers_reject_unsafe_integers() {
    #[qubit::handler(query)]
    fn number(_ctx: (), decimal: String) -> serde_json::Number {
        decimal.parse().unwrap()
    }
    let app = Router::new().handler(number).as_plain_http(());
    for (decimal, safe) in [
        ("1.25", true),
        ("9007199254740991", true),
        ("9007199254740993", false),
        ("-9007199254740993", false),
    ] {
        for typed in [true, false] {
            let mut request = Request::get(format!("/number?args=%5B%22{decimal}%22%5D"));
            if typed {
                request = request.header(header::ACCEPT, "application/vnd.qubit.tagged+json");
            }
            let res = app
                .clone()
                .oneshot(request.body(Body::empty()).unwrap())
                .await
                .unwrap();
            let status = res.status();
            let body = to_bytes(res.into_body(), 1024).await.unwrap();
            if typed && !safe {
                assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
                assert_eq!(
                    serde_json::from_slice::<Value>(&body).unwrap()["code"],
                    -32603
                );
            } else {
                assert_eq!(status, StatusCode::OK);
                assert_eq!(body.as_ref(), decimal.as_bytes());
            }
        }
    }
}

#[tokio::test]
#[cfg(target_pointer_width = "64")]
async fn typed_mutations_validate_integers_before_writing() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static WRITES: AtomicUsize = AtomicUsize::new(0);

    #[qubit::handler(mutation)]
    fn write(_ctx: (), size: usize) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        size.to_string()
    }
    #[qubit::ts]
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Key {
        Local(usize),
        Global(u64),
    }
    #[qubit::handler(mutation)]
    async fn assign(_ctx: (), key: Key) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        match key {
            Key::Local(n) => format!("local {n}"),
            Key::Global(n) => format!("global {n}"),
        }
    }
    let router = Router::new().handler(write).handler(assign);
    let app = router.as_plain_http(());
    let send = |path, body, accept| {
        app.clone().oneshot(
            Request::post(path)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ACCEPT, accept)
                .body(Body::from(body))
                .unwrap(),
        )
    };
    let typed = "application/vnd.qubit.tagged+json";
    for (path, body) in [("/write", "[9007199254740992]"), ("/assign", "[7]")] {
        let response = send(path, body, typed).await.unwrap();
        assert_eq!(WRITES.load(Ordering::SeqCst), 0, "{path}");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let error: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024).await.unwrap()).unwrap();
        assert_eq!(error["code"], -32602);
    }
    for (path, body, accept) in [
        ("/write", "[9007199254740991]", typed),
        ("/write", "[9007199254740992]", "application/json"),
        ("/assign", "[7]", "application/json"),
    ] {
        assert_eq!(
            send(path, body, accept).await.unwrap().status(),
            StatusCode::OK
        );
    }
    assert_eq!(WRITES.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn plain_routes_enforce_the_wire_contract() {
    #[qubit::handler(query)]
    async fn sequence() -> impl futures::Stream<Item = i32> {
        futures::stream::iter([22])
    }
    let router = Router::new()
        .handler(sequence)
        .handler(subtract)
        .handler(ticks)
        .nest("catalog", Router::new().handler(lookup));
    let app = axum::Router::new().nest("/rpc", router.as_plain_http(()));
    let send = |method, path, body| {
        app.clone().oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header(header::CONTENT_TYPE, "application/json")
                .extension(String::from("book"))
                .body(Body::from(body))
                .unwrap(),
        )
    };

    for (verb, path, body, expected) in [
        (
            "GET",
            "/rpc/catalog/lookup?args=%5B%22A%2BB%22%5D",
            "",
            json!("book:A+B"),
        ),
        ("POST", "/rpc/subtract", "[9,2]", json!({"Ok": 7})),
        ("POST", "/rpc/subtract", "[2,9]", json!({"Err": 9})),
    ] {
        let res = send(verb, path, body).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = to_bytes(res.into_body(), 1024).await.unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
    }
    for (verb, path, body) in [
        ("GET", "/rpc/catalog/lookup", ""),
        ("GET", "/rpc/catalog/lookup?args=oops", ""),
        ("GET", "/rpc/catalog/lookup?args=%5B42%5D", ""),
        ("POST", "/rpc/subtract", "[4]"),
        ("POST", "/rpc/subtract", r#"{"params":[9,2]}"#),
    ] {
        let res = send(verb, path, body).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let bytes = to_bytes(res.into_body(), 1024).await.unwrap();
        let error: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(error["code"], -32602);
        assert!(error.get("jsonrpc").is_none());
    }
    for (verb, path, allowed) in [
        ("POST", "/rpc/catalog/lookup", "GET"),
        ("HEAD", "/rpc/catalog/lookup", "GET"),
        ("GET", "/rpc/subtract", "POST"),
    ] {
        let res = send(verb, path, "").await.unwrap();
        assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(res.headers()[header::ALLOW], allowed);
    }
    assert_eq!(
        send("GET", "/rpc/sequence", "").await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    for path in ["/rpc/lookup", "/rpc/ticks", "/rpc/ticks_unsub"] {
        assert_eq!(
            send("POST", path, "[]").await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
    }
}
