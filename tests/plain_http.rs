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
async fn flattened_map_replies_preserve_wide_values_without_a_sibling() {
    use std::{
        collections::BTreeMap,
        sync::atomic::{AtomicUsize, Ordering::SeqCst},
    };
    static WRITES: AtomicUsize = AtomicUsize::new(0);

    #[derive(Clone, serde::Serialize, ts_rs::TS)]
    struct Totals {
        #[serde(flatten)]
        counts: BTreeMap<String, u64>,
    }
    #[qubit::handler(mutation)]
    fn save(_ctx: (), amount: u64) -> Totals {
        WRITES.fetch_add(1, SeqCst);
        Totals {
            counts: [("amount".into(), amount)].into(),
        }
    }
    #[qubit::handler(mutation)]
    fn direct(_ctx: (), amount: u64) -> BTreeMap<String, u64> {
        save((), amount).counts
    }
    #[qubit::handler(mutation)]
    fn sibling(_ctx: (), amount: u64) -> (Totals, u64) {
        (save((), amount), 42)
    }
    let app = Router::new()
        .handler(save)
        .handler(direct)
        .handler(sibling)
        .as_plain_http(());
    for amount in [7, 9007199254740993, u64::MAX] {
        let tagged = json!({"amount": format!("i{amount}")});
        for (path, accept, expected) in [
            ("/save", "application/json", json!({"amount": amount})),
            ("/save", "application/vnd.qubit.tagged+json", tagged.clone()),
            (
                "/direct",
                "application/vnd.qubit.tagged+json",
                tagged.clone(),
            ),
            (
                "/sibling",
                "application/vnd.qubit.tagged+json",
                json!([tagged, "i42"]),
            ),
        ] {
            let before = WRITES.load(SeqCst);
            let req = Request::post(path)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ACCEPT, accept)
                .body(Body::from(format!("[{amount}]")))
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(WRITES.load(SeqCst) - before, 1);
            assert_eq!(res.status(), StatusCode::OK, "{path}: {amount} ({accept})");
            let value: Value =
                serde_json::from_slice(&to_bytes(res.into_body(), 1024).await.unwrap()).unwrap();
            assert_eq!(value, expected);
        }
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
        ("9007199254740993.0", false),
        ("9007199254740993e0", false),
        ("-9.007199254740993e15", false),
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
                let expected = decimal.parse::<serde_json::Number>().unwrap();
                assert_eq!(body.as_ref(), expected.to_string().as_bytes());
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
    #[derive(serde::Deserialize, ts_rs::TS)]
    struct Data {
        size: usize,
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    #[serde(tag = "kind")]
    enum Tag {
        Local { id: usize },
        Global { id: u64 },
    }
    #[qubit::handler(mutation)]
    fn nested(_ctx: (), size: Option<usize>, data: Data, tag: Tag, key: Option<Key>) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        assert!(key.is_none());
        let id = match tag {
            Tag::Local { id } => id as u64,
            Tag::Global { id } => id,
        };
        format!("{size:?}:{}:{id}", data.size)
    }
    let router = Router::new().handler(write).handler(assign).handler(nested);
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
    for (path, body) in [
        ("/write", "[9007199254740992]"),
        ("/assign", "[7]"),
        (
            "/nested",
            r#"[9007199254740992,{"size":7},{"kind":"Global","id":7},null]"#,
        ),
        (
            "/nested",
            r#"[null,{"size":9007199254740992},{"kind":"Global","id":7},null]"#,
        ),
        (
            "/nested",
            r#"[null,{"size":7},{"id":9007199254740992,"kind":"Local"},null]"#,
        ),
        ("/nested", r#"[null,{"size":7},{"kind":"Local","id":7},7]"#),
    ] {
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
    for id in [7, 9007199254740993, u64::MAX] {
        let body = format!(r#"[7,{{"size":8}},{{"kind":"Global","id":{id}}},null]"#);
        let req = Request::post("/nested")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, typed)
            .body(Body::from(body))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            to_bytes(res.into_body(), 1024).await.unwrap(),
            format!(r#""sSome(7):8:{id}""#)
        );
    }
    assert_eq!(WRITES.load(Ordering::SeqCst), 6);
}

#[tokio::test]
#[cfg(target_pointer_width = "64")]
async fn normalized_numbers_use_the_rust_destination_type() {
    use std::{
        collections::BTreeMap,
        sync::atomic::{AtomicUsize, Ordering},
    };
    static WRITES: AtomicUsize = AtomicUsize::new(0);

    #[derive(serde::Deserialize, ts_rs::TS)]
    struct Small {
        size: usize,
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    struct Big {
        size: u64,
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    #[serde(tag = "kind")]
    enum Selection {
        Local(Small),
        Global(Big),
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    struct Bucket {
        sizes: BTreeMap<String, usize>,
        size: f64,
        ids: BTreeMap<String, u128>,
    }
    #[qubit::handler(mutation)]
    fn store(
        _ctx: (),
        map: BTreeMap<String, usize>,
        bucket: Bucket,
        selection: Selection,
    ) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        let selected = match selection {
            Selection::Local(v) => v.size as u64,
            Selection::Global(v) => v.size,
        };
        format!(
            "{}:{}:{}:{}:{selected}",
            map["a"], bucket.sizes["b"], bucket.size, bucket.ids["c"]
        )
    }
    let app = Router::new().handler(store).as_plain_http(());
    for (a, b, kind, size, valid) in [
        (1u64 << 53, 7, "Local", 8, false),
        (7, 1u64 << 53, "Local", 8, false),
        (7, 8, "Local", 1 << 53, false),
        (7, 8, "Local", (1 << 53) - 1, true),
        (7, 8, "Global", u64::MAX, true),
    ] {
        let before = WRITES.load(Ordering::SeqCst);
        let body = format!(
            r#"[{{"a":{a}}},{{"sizes":{{"b":{b}}},"size":9007199254740992,"ids":{{"c":{}}}}},{{"size":{size},"kind":"{kind}"}}]"#,
            u128::MAX
        );
        let req = Request::post("/store")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/vnd.qubit.tagged+json")
            .body(Body::from(body))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let body: Value =
            serde_json::from_slice(&to_bytes(res.into_body(), 1024).await.unwrap()).unwrap();
        assert_eq!(WRITES.load(Ordering::SeqCst) - before, usize::from(valid));
        if valid {
            assert_eq!(status, StatusCode::OK);
            assert_eq!(body, format!("s7:8:9007199254740992:{}:{size}", u128::MAX));
        } else {
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(body["code"], -32602);
        }
    }
}

#[tokio::test]
#[cfg(feature = "ts-serde-json")]
async fn typed_mixed_arguments_preserve_fields_and_decimal_precision() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static WRITES: AtomicUsize = AtomicUsize::new(0);

    #[derive(serde::Deserialize, ts_rs::TS)]
    struct Row {
        id: u64,
        size: usize,
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    #[serde(tag = "kind")]
    enum Event {
        Rate { rate: f64 },
    }
    #[qubit::handler(mutation)]
    fn store(_ctx: (), row: Row, rate: f64) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        format!("{}:{}:{rate}", row.id, row.size)
    }
    #[qubit::handler(mutation)]
    async fn later(_ctx: (), row: Row, rate: f64) -> String {
        store((), row, rate)
    }
    #[qubit::handler(mutation)]
    fn mixed(_ctx: (), n: serde_json::Number, data: Value, event: Event, wide: u128) -> String {
        let Event::Rate { rate } = event;
        WRITES.fetch_add(1, Ordering::SeqCst);
        format!("{n}:{}:{rate}:{wide}", data["amount"])
    }
    let app = Router::new()
        .handler(store)
        .handler(later)
        .handler(mixed)
        .as_plain_http(());
    let post = async |path: &str, body: String, expected: Option<String>| {
        let before = WRITES.load(Ordering::SeqCst);
        let req = Request::post(path)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/vnd.qubit.tagged+json")
            .body(Body::from(body))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let value: Value =
            serde_json::from_slice(&to_bytes(res.into_body(), 1024).await.unwrap()).unwrap();
        assert_eq!(
            WRITES.load(Ordering::SeqCst) - before,
            usize::from(expected.is_some()),
            "{path}: {value}"
        );
        if let Some(expected) = expected {
            assert_eq!(status, StatusCode::OK);
            assert_eq!(value, format!("s{expected}"));
        } else {
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(value["code"], -32602);
        }
    };
    for path in ["/store", "/later"] {
        for rate in ["1", "1.25", "9007199254740992"] {
            post(
                path,
                format!(r#"[{{"id":11,"id":12,"size":7}},{rate}]"#),
                None,
            )
            .await;
            post(
                path,
                format!(r#"[{{"id":11,"size":7}},{rate}]"#),
                Some(format!("11:7:{rate}")),
            )
            .await;
        }
    }
    for decimal in ["9007199254740993.0", "1.234567890123456789", "1.2300"] {
        let expected: serde_json::Number = serde_json::from_str(decimal).unwrap();
        let args = |event: &str| {
            format!(
                r#"[{decimal},{{"amount":{decimal}}},{event},{}]"#,
                u128::MAX
            )
        };
        post(
            "/mixed",
            args(r#"{"kind":"Rate","rate":1.25}"#),
            Some(format!("{expected}:{expected}:1.25:{}", u128::MAX)),
        )
        .await;
        post(
            "/mixed",
            args(r#"{"kind":"Rate","rate":1.25,"rate":2.5}"#),
            None,
        )
        .await;
    }
}

#[tokio::test]
#[cfg(target_pointer_width = "64")]
async fn typed_intersections_preserve_the_selected_numeric_binding() {
    use std::{
        collections::BTreeMap,
        sync::atomic::{AtomicUsize, Ordering},
    };
    static WRITES: AtomicUsize = AtomicUsize::new(0);

    #[derive(serde::Deserialize, ts_rs::TS)]
    struct Payload<T> {
        id: T,
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    struct Wrapped<T>(Payload<T>);
    #[derive(serde::Deserialize, ts_rs::TS)]
    struct Alias<T>(Wrapped<T>);
    #[derive(serde::Deserialize, ts_rs::TS)]
    #[serde(tag = "kind")]
    enum Event {
        Wide(Alias<u64>),
        Local(Alias<usize>),
        Float(Alias<f64>),
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    struct Counters<T> {
        id: u64,
        #[serde(flatten)]
        extra: BTreeMap<String, T>,
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    struct Money {
        #[ts(type = "bigint")]
        id: u64,
    }

    #[qubit::handler(mutation)]
    fn event(_ctx: (), item: Option<Event>) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        match item.unwrap() {
            Event::Wide(Alias(Wrapped(v))) => v.id.to_string(),
            Event::Local(Alias(Wrapped(v))) => v.id.to_string(),
            Event::Float(Alias(Wrapped(v))) => v.id.to_string(),
        }
    }
    #[qubit::handler(mutation)]
    fn counters(
        _ctx: (),
        wide: Counters<u64>,
        local: Counters<usize>,
        floats: Counters<f64>,
        money: Money,
    ) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        format!(
            "{}:{}:{}:{}:{}:{}:{}",
            wide.id,
            wide.extra["a"],
            local.id,
            local.extra["a"],
            floats.id,
            floats.extra["a"],
            money.id
        )
    }
    let app = Router::new()
        .handler(event)
        .handler(counters)
        .as_plain_http(());
    let check = async |path: &str, body: String, expected: Option<String>| {
        let before = WRITES.load(Ordering::SeqCst);
        let req = Request::post(path)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/vnd.qubit.tagged+json")
            .body(Body::from(body))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let value: Value =
            serde_json::from_slice(&to_bytes(res.into_body(), 1024).await.unwrap()).unwrap();
        assert_eq!(
            WRITES.load(Ordering::SeqCst) - before,
            usize::from(expected.is_some()),
            "{path}: {value}"
        );
        if let Some(expected) = expected {
            assert_eq!(status, StatusCode::OK);
            assert_eq!(value, format!("s{expected}"));
        } else {
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(value["code"], -32602);
        }
    };
    for (kind, id, valid) in [
        ("Wide", 7, true),
        ("Wide", 9007199254740993, true),
        ("Wide", u64::MAX, true),
        ("Local", 9007199254740991, true),
        ("Local", 9007199254740992, false),
        ("Float", 9007199254740992, true),
    ] {
        check(
            "/event",
            format!(r#"[{{"id":{id},"kind":"{kind}"}}]"#),
            valid.then(|| id.to_string()),
        )
        .await;
    }
    for (id, local) in [(9007199254740993, 8u64), (u64::MAX, 8), (7, 1 << 53)] {
        let body = format!(
            r#"[{{"id":7,"a":{id}}},{{"id":{id},"a":{local}}},{{"id":1,"a":9007199254740992}},{{"id":{id}}}]"#
        );
        check(
            "/counters",
            body,
            (local == 8).then(|| format!("7:{id}:{id}:8:1:9007199254740992:{id}")),
        )
        .await;
    }
}

#[tokio::test]
async fn typed_record_checks_follow_wrappers_and_ignore_nested_keys() {
    #[derive(Clone, serde::Serialize, ts_rs::TS)]
    struct Conflict {
        #[ts(type = "number")]
        id: u64,
        other: u64,
    }
    #[derive(Clone, serde::Serialize, ts_rs::TS)]
    #[serde(transparent)]
    struct Wrapper(Conflict);
    #[derive(Clone, serde::Serialize, ts_rs::TS)]
    struct Inner {
        label: String,
        id: usize,
    }
    #[derive(Clone, serde::Serialize, ts_rs::TS)]
    struct Outer {
        id: u64,
        #[ts(inline)]
        child: Inner,
    }
    #[derive(Clone, serde::Serialize, ts_rs::TS)]
    struct Flat {
        #[ts(type = "number")]
        bad: u64,
        other: u64,
        #[serde(flatten)]
        child: Inner,
    }
    #[derive(Clone, serde::Serialize, ts_rs::TS)]
    struct ConflictMap {
        #[ts(type = "number")]
        id: u64,
        #[serde(flatten)]
        extra: std::collections::BTreeMap<String, usize>,
    }
    #[qubit::handler(query)]
    fn paired() -> (ConflictMap, u64) {
        (
            ConflictMap {
                id: 7,
                extra: [("other".into(), 123)].into(),
            },
            11,
        )
    }
    #[qubit::handler(query)]
    fn flat() -> Flat {
        Flat {
            bad: 7,
            other: 11,
            child: outer().child,
        }
    }
    #[qubit::handler(query)]
    fn boxed() -> Box<Conflict> {
        Box::new(Conflict { id: 7, other: 11 })
    }
    #[qubit::handler(query)]
    fn wrapped() -> Wrapper {
        Wrapper(*boxed())
    }
    #[qubit::handler(query)]
    fn outer() -> Outer {
        Outer {
            id: 9007199254740993,
            child: Inner {
                label: "ok".into(),
                id: 7,
            },
        }
    }
    let app = Router::new()
        .handler(boxed)
        .handler(wrapped)
        .handler(flat)
        .handler(paired)
        .handler(outer)
        .as_plain_http(());
    for path in ["/boxed", "/wrapped", "/flat", "/paired", "/outer"] {
        let req = Request::get(path)
            .header(header::ACCEPT, "application/vnd.qubit.tagged+json")
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        if path == "/outer" {
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(
                to_bytes(res.into_body(), 1024).await.unwrap(),
                r#"{"id":"i9007199254740993","child":{"label":"sok","id":7}}"#
            );
        } else {
            assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR, "{path}");
        }
    }
}

#[tokio::test]
async fn plain_routes_enforce_the_wire_contract() {
    #[qubit::handler(subscription)]
    fn ready() -> bool {
        true
    }
    #[qubit::handler(query)]
    async fn sequence() -> impl futures::Stream<Item = i32> {
        futures::stream::iter([22])
    }
    let router = Router::new()
        .handler(ready)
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
        ("GET", "/rpc/ready", "", json!(true)),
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
        ("GET", "/rpc/ready?tenant=2&args=[]&args=[]", ""),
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
        ("POST", "/rpc/ready", "GET"),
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
