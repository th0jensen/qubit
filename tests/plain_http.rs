use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use axum::body::{Body, to_bytes};
use http::{Request, header};
use qubit::Router;
use tower::ServiceExt;

#[tokio::test]
async fn plain_routes_preserve_tokens_and_reject_invalid_writes() {
    type Count = Arc<AtomicUsize>;
    #[qubit::handler(mutation)]
    fn write(count: Count, value: u128) -> u128 {
        count.fetch_add(1, Ordering::SeqCst);
        value
    }
    #[qubit::handler(query, name = "item.read")]
    fn read(_ctx: Count, value: u128) -> u128 {
        value
    }
    #[qubit::handler(query)]
    async fn stream() -> impl futures::Stream<Item = u32> {
        futures::stream::empty()
    }
    #[qubit::handler(query)]
    fn fail() -> qubit::QubitResult<()> {
        Err(std::io::Error::other("private").into())
    }

    let count = Count::default();
    let plain = Router::new()
        .handler(write)
        .handler(read)
        .handler(stream)
        .handler(fail)
        .as_plain_http(count.clone());
    let app = axum::Router::new().nest("/{path}", plain);
    let send = |method, path: &str, body, mime| {
        app.clone().oneshot(
            Request::builder()
                .method(method)
                .uri(format!("/tenant/{path}"))
                .header(header::CONTENT_TYPE, mime)
                .body(Body::from(body))
                .unwrap(),
        )
    };
    let json = "application/json";
    for (method, path, body, mime, status) in [
        ("GET", "item/read?args=[]&args=[]", "", json, 400),
        ("GET", "item/read?args=null", "", json, 400),
        ("POST", "write", "[3] trailing", json, 400),
        ("POST", "write", "[3,4]", json, 400),
        ("POST", "write", "[\"private\"]", json, 400),
        ("POST", "write", "{}", json, 400),
        ("POST", "write", "[3]", "text/plain", 415),
        ("GET", "stream", "", json, 404),
        ("POST", "stream_unsub", "[]", json, 404),
        ("GET", "fail", "", json, 500),
    ] {
        let res = send(method, path, body, mime).await.unwrap();
        assert_eq!(res.status(), status, "{path} {body}");
        assert_eq!(res.headers()[header::CONTENT_TYPE], json);
        let bytes = to_bytes(res.into_body(), 1024).await.unwrap();
        let error: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(!error.to_string().contains("private"));
        assert_eq!(
            error["code"],
            match status {
                404 => -32601,
                500 => -32603,
                _ => -32602,
            }
        );
    }
    for (method, path, allow) in [
        ("GET", "write?args=[7]", "POST"),
        ("HEAD", "item.read", "GET"),
        ("POST", "item/read", "GET"),
    ] {
        let res = send(method, path, "[7]", json).await.unwrap();
        assert_eq!(res.status(), 405);
        assert_eq!(res.headers()[header::ALLOW], allow);
    }
    assert_eq!(count.load(Ordering::SeqCst), 0);
    let digits = "340282366920938463463374607431768211455";
    for path in ["item.read", "item/read", "write"] {
        let res = if path == "write" {
            send(
                "POST",
                path,
                "[340282366920938463463374607431768211455]",
                json,
            )
            .await
        } else {
            send("GET", &format!("{path}?args=[{digits}]"), "", json).await
        }
        .unwrap();
        assert_eq!(res.status(), 200);
        assert_eq!(res.headers()[header::CONTENT_TYPE], json);
        assert_eq!(to_bytes(res.into_body(), 1024).await.unwrap(), digits);
    }
    assert_eq!(count.load(Ordering::SeqCst), 1);
}
