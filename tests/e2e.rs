use qubit::{Router, TypeScript};

#[tokio::test]
async fn unary_decode_errors_are_private_and_do_not_write() {
    use serde_json::{Value, json};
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
    let module = Router::new()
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

#[qubit::ts]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
struct Page<T> {
    item: T,
}

#[qubit::ts]
#[derive(serde::Deserialize)]
struct Batch {
    index: usize,
    amount: f64,
}

type Rate = f32;
type Offset = usize;

#[qubit::ts]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(untagged)]
enum Quote {
    Order {
        price: f64,
        #[ts(type = "number")]
        count: Rate,
    },
    Label(String),
}

#[qubit::rpc_type]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(untagged)]
enum InlineChoice {
    A {
        id: u32,
        #[ts(inline)]
        n: Rate,
        #[ts(inline)]
        offset: Offset,
    },
    B(String),
}

#[qubit::ts]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(tag = "kind")]
enum OptionalReading {
    V {
        id: u32,
        #[ts(inline)]
        n: Option<Rate>,
        #[ts(inline)]
        off: Option<Offset>,
    },
}

type Samples<T> = Option<Box<Vec<Option<T>>>>;

#[qubit::rpc_type]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(tag = "kind")]
enum Readings {
    V {
        id: u32,
        #[ts(inline)]
        n: Samples<Rate>,
        #[ts(inline)]
        off: Samples<Offset>,
    },
}

#[qubit::rpc_type]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(transparent)]
struct CustomerId {
    value: u64,
}

#[qubit::rpc_type]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(transparent)]
struct Wrapper<T> {
    inner: T,
}

#[qubit::rpc_type]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
struct Metrics {
    count: u64,
    #[serde(flatten)]
    extra: std::collections::BTreeMap<String, u64>,
}

#[qubit::handler(mutation)]
fn metrics(_ctx: (), values: Metrics) -> Metrics {
    values
}

#[qubit::rpc_type]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
struct Memo {
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    other: Option<String>,
}

#[qubit::handler(mutation)]
fn memo(_ctx: (), item: Memo) -> Memo {
    item
}

#[qubit::rpc_type]
#[derive(serde::Deserialize)]
struct EntryRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    secret: String,
    items: Vec<u32>,
}

#[qubit::rpc_type]
#[derive(Clone, serde::Serialize)]
struct EntryReply {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    items: Vec<u32>,
}

#[qubit::handler(mutation)]
fn entry(_ctx: (), input: EntryRequest) -> EntryReply {
    assert_eq!(input.secret, "key");
    EntryReply {
        note: input.note,
        items: input.items,
    }
}

#[allow(non_camel_case_types)]
#[qubit::rpc_type]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
enum External {
    In_Progress,
    #[serde(rename = "a\\b")]
    Unit,
    #[serde(rename = "say\"hi")]
    Message(String),
}

#[qubit::rpc_type]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(tag = "kind")]
enum Internal {
    #[serde(rename = "line\n\r\t")]
    Line { text: String },
}

#[qubit::rpc_type]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(tag = "tag\\b", content = "data\\n")]
enum Adjacent {
    #[serde(rename = "\u{8}\u{c}\x007")]
    Control(String),
}

type Variants = (External, External, Internal, Adjacent);

#[qubit::handler(mutation)]
fn variants(_ctx: (), input: Variants) -> Variants {
    input
}

#[allow(non_snake_case)]
#[qubit::rpc_type]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
struct AccountFields {
    userID: String,
    #[serde(rename = "as-is")]
    name: String,
    changes: Vec<AccountChange>,
}

#[allow(non_snake_case)]
#[qubit::rpc_type]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(rename_all_fields = "kebab-case")]
enum AccountChange {
    Added {
        userID_code: String,
    },
    #[serde(rename_all = "camelCase")]
    Edited {
        userID_code: String,
        #[serde(rename = "as-is")]
        name: String,
    },
}

#[qubit::handler(mutation)]
fn account_fields(_ctx: (), input: AccountFields) -> AccountFields {
    input
}

#[tokio::test]
async fn serde_wire_shapes() {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use serde_json::{Value, json};
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use tower::ServiceExt;

    static WRITES: AtomicUsize = AtomicUsize::new(0);
    #[qubit::handler(mutation)]
    fn save_id(_ctx: (), id: CustomerId) -> CustomerId {
        WRITES.fetch_add(1, SeqCst);
        id
    }
    #[qubit::handler(mutation)]
    fn wrap(_ctx: (), id: Wrapper<u64>) -> Wrapper<u64> {
        WRITES.fetch_add(1, SeqCst);
        id
    }
    let router = qubit::handlers!(
        save_id,
        memo,
        wrap,
        metrics,
        entry,
        variants,
        account_fields
    );
    let bindings = router
        .as_codegen()
        .generate_type(TypeScript::new())
        .unwrap();
    assert!(bindings.contains("type Wrapper<T> = T"), "{bindings}");
    let plain = router.as_plain_http(());
    let rpc = router.as_rpc(()).into_module();
    for (request, reply) in [
        (json!({"secret":"key", "items":[]}), json!({})),
        (
            json!({"secret":"key", "items":[7], "note":"ok"}),
            json!({"items":[7], "note":"ok"}),
        ),
    ] {
        let result: Value = rpc.call("entry", [request]).await.unwrap();
        assert_eq!(result, reply);
    }
    for invalid in [json!({"secret":"key"}), json!({"items":[]})] {
        assert!(rpc.call::<_, Value>("entry", [invalid]).await.is_err());
    }
    for (method, value, tagged) in [
        (
            "account_fields",
            json!({"userID":"a","as-is":"b","changes":[{"Added":{"userID-code":"c"}},{"Edited":{"userIDCode":"d","as-is":"e"}}]}),
            json!({"userID":"sa","as-is":"sb","changes":[{"Added":{"userID-code":"sc"}},{"Edited":{"userIDCode":"sd","as-is":"se"}}]}),
        ),
        (
            "variants",
            json!(["in_Progress", "a\\b", {"kind":"line\n\r\t","text":"v"}, {"tag\\b":"\u{8}\u{c}\x007","data\\n":"v"}]),
            json!(["sin_Progress", "sa\\b", {"kind":"sline\n\r\t","text":"sv"}, {"tag\\b":"s\u{8}\u{c}\x007","data\\n":"sv"}]),
        ),
        (
            "variants",
            json!(["a\\b", {"say\"hi":"v"}, {"kind":"line\n\r\t","text":"v"}, {"tag\\b":"\u{8}\u{c}\x007","data\\n":"v"}]),
            json!(["sa\\b", {"say\"hi":"sv"}, {"kind":"sline\n\r\t","text":"sv"}, {"tag\\b":"s\u{8}\u{c}\x007","data\\n":"sv"}]),
        ),
        ("save_id", json!(7), json!("i7")),
        ("save_id", json!(u64::MAX), json!("i18446744073709551615")),
        ("wrap", json!(7), json!("i7")),
        ("wrap", json!(u64::MAX), json!("i18446744073709551615")),
        (
            "metrics",
            json!({"count":7,"x":42}),
            json!({"count":"i7","x":"i42"}),
        ),
        ("memo", json!({"other":null}), json!({"other":null})),
        (
            "memo",
            json!({"note":"ok","other":null}),
            json!({"note":"sok","other":null}),
        ),
    ] {
        let writes = usize::from(matches!(method, "save_id" | "wrap"));
        let before = WRITES.load(SeqCst);
        let result: Value = rpc.call(method, [value.clone()]).await.unwrap();
        assert_eq!(WRITES.load(SeqCst) - before, writes);
        assert_eq!(result, value);
        for (accept, expected) in [
            ("application/json", &value),
            ("application/vnd.qubit.tagged+json", &tagged),
        ] {
            let before = WRITES.load(SeqCst);
            let req = Request::post(format!("/{method}"))
                .header("content-type", "application/json")
                .header("accept", accept)
                .body(Body::from(format!("[{value}]")))
                .unwrap();
            let res = plain.clone().oneshot(req).await.unwrap();
            assert_eq!(WRITES.load(SeqCst) - before, writes);
            assert_eq!(res.status(), 200, "{method} {value} {accept}");
            let payload: Value =
                serde_json::from_slice(&to_bytes(res.into_body(), 1024).await.unwrap()).unwrap();
            assert_eq!(&payload, expected);
        }
    }
    #[cfg(feature = "openrpc")]
    {
        let doc = router.openrpc("Serde", "1").unwrap();
        for name in [
            "a\\b",
            "say\"hi",
            "line\n\r\t",
            "\u{8}\u{c}\x007",
            "tag\\b",
            "data\\n",
        ] {
            assert!(
                doc["components"]["schemas"]
                    .to_string()
                    .contains(&json!(name).to_string()),
                "{doc}"
            );
        }
        for method in ["save_id", "wrap"] {
            let id = doc["methods"]
                .as_array()
                .unwrap()
                .iter()
                .find(|m| m["name"] == method)
                .unwrap();
            for schema in [&id["params"][0]["schema"], &id["result"]["schema"]] {
                assert_eq!(schema["type"], "integer");
                assert_eq!(schema["format"], "uint64");
            }
        }
        let schemas = &doc["components"]["schemas"];
        for direction in ["Input", "Output"] {
            let fields = &schemas[format!("{direction}AccountFields")]["properties"];
            assert!(fields.get("userID").is_some(), "{fields}");
            assert!(fields.get("as-is").is_some(), "{fields}");
        }
        let request = &schemas["InputEntryRequest"];
        assert_eq!(request["required"], json!(["secret", "items"]));
        let reply = &schemas["OutputEntryReply"];
        assert!(reply.get("required").is_none());
        assert!(reply["properties"].get("secret").is_none());
        assert_eq!(reply["properties"]["items"]["type"], "array");
        assert_eq!(reply["properties"]["note"]["type"], "string");
        let input = &schemas["InputMemo"];
        assert!(input.get("required").is_none());
        assert_eq!(
            input["properties"]["note"]["type"],
            json!(["string", "null"])
        );
        let output = &schemas["OutputMemo"];
        assert_eq!(output["required"], json!(["other"]));
        assert_eq!(output["properties"]["note"]["type"], "string");
        assert_eq!(
            output["properties"]["other"]["type"],
            json!(["string", "null"])
        );
    }
}

#[qubit::rpc_type(rename = "ValidName")]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(tag = "kind", rename = "wire-name", deny_unknown_fields)]
struct Tagged {
    value: u32,
}

#[qubit::rpc_type]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TagRequest {
    value: u32,
    #[serde(skip, rename = "value")]
    _ignored: u32,
}

#[qubit::handler(query)]
fn tagged(_ctx: (), input: TagRequest) -> Tagged {
    Tagged { value: input.value }
}

#[tokio::test]
async fn strict_struct_tags_are_output_only() {
    use serde_json::{Value, json};

    #[qubit::handler(query)]
    fn shared(_ctx: (), input: Tagged) -> Tagged {
        input
    }
    #[qubit::handler(query)]
    fn nested_tag(_ctx: (), _input: Vec<Tagged>) {}

    let router = qubit::handlers!(shared, tagged);
    let rpc = router.as_rpc(()).into_module();
    let reply = json!({"kind":"wire-name","value":7});
    for method in ["shared", "tagged"] {
        assert_eq!(
            rpc.call::<_, Value>(method, [json!({"value":7})])
                .await
                .unwrap(),
            reply
        );
        assert!(rpc.call::<_, Value>(method, [reply.clone()]).await.is_err());
    }
    #[cfg(feature = "openrpc")]
    {
        let doc = router.openrpc("Tags", "1").unwrap();
        let result = &doc["methods"][0]["result"]["schema"];
        let schema =
            jsonschema::draft7::new(&json!({"components":doc["components"], "allOf":[result]}))
                .unwrap();
        assert!(schema.is_valid(&reply));
        assert!(!schema.is_valid(&json!({"kind":"ValidName","value":7})));
    }

    let path = std::env::temp_dir().join(format!("qubit-tag-{}.ts", std::process::id()));
    std::fs::write(&path, "previous").unwrap();
    for (router, method) in [
        (router, "shared"),
        (qubit::handlers!(nested_tag), "nested_tag"),
    ] {
        let error = router
            .as_codegen()
            .write_type(&path, TypeScript::new())
            .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        for detail in [method, "tag", "deny_unknown_fields", "request"] {
            assert!(error.to_string().contains(detail), "{error}");
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "previous");
    }
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn rpc_registration_does_not_render_typescript() {
    #[derive(Clone, serde::Serialize)]
    struct ServerOnly(u32);
    impl ts_rs::TS for ServerOnly {
        type WithoutGenerics = Self;
        type OptionInnerType = Self;
        fn name(_: &ts_rs::Config) -> String {
            panic!("unexpected TypeScript name lookup")
        }
        fn inline(_: &ts_rs::Config) -> String {
            panic!("unexpected TypeScript rendering")
        }
    }
    #[qubit::handler(query)]
    fn read() -> ServerOnly {
        ServerOnly(42)
    }

    let module = Router::new().handler(read).as_rpc(()).into_module();
    assert_eq!(module.call::<_, u32>("read", [0u32; 0]).await.unwrap(), 42);
}

#[qubit::rpc_type]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
struct InnerRecord {
    #[serde(rename = "n")]
    number: u32,
}

#[qubit::rpc_type]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
struct NestedRecord {
    label: String,
    #[serde(flatten)]
    inner: InnerRecord,
}

#[test]
fn flattened_record_names_must_be_unique() {
    #[qubit::rpc_type]
    #[derive(Clone, serde::Deserialize, serde::Serialize)]
    struct Outer {
        n: String,
        #[serde(flatten)]
        child: NestedRecord,
    }
    #[qubit::rpc_type]
    #[derive(Clone, serde::Deserialize, serde::Serialize)]
    struct Siblings {
        #[serde(flatten)]
        first: NestedRecord,
        #[serde(flatten)]
        second: InnerRecord,
    }
    #[qubit::rpc_type]
    #[derive(Clone, serde::Deserialize, serde::Serialize)]
    struct Optional {
        #[serde(flatten)]
        inner: InnerRecord,
        #[serde(skip_serializing_if = "Option::is_none")]
        n: Option<u32>,
    }
    #[qubit::handler(query)]
    fn optional(_ctx: (), _input: Optional) {}
    #[qubit::handler(query)]
    fn receive(_ctx: (), _input: Outer) {}
    #[qubit::handler(query)]
    fn send() -> Siblings {
        unreachable!()
    }
    #[qubit::handler(query)]
    fn echo(_ctx: (), input: NestedRecord) -> NestedRecord {
        input
    }

    #[cfg(feature = "openrpc")]
    {
        use serde_json::json;
        let doc = qubit::handlers!(echo).openrpc("Records", "1").unwrap();
        let method = &doc["methods"][0];
        for schema in [&method["params"][0]["schema"], &method["result"]["schema"]] {
            let validator =
                jsonschema::draft7::new(&json!({"components":doc["components"], "allOf":[schema]}))
                    .unwrap();
            assert!(validator.is_valid(&json!({"label":"ok","n":7})));
            assert!(!validator.is_valid(&json!({"label":"ok","n":"seven"})));
        }
    }
    let path = std::env::temp_dir().join(format!("qubit-record-{}.ts", std::process::id()));
    qubit::handlers!(echo)
        .as_codegen()
        .write_type(&path, TypeScript::new())
        .unwrap();
    let previous = std::fs::read(&path).unwrap();
    for router in [
        qubit::handlers!(receive),
        qubit::handlers!(send),
        qubit::handlers!(optional),
    ] {
        #[cfg(feature = "openrpc")]
        let schema = router.openrpc("Records", "1");
        let bindings = router.as_codegen().write_type(&path, TypeScript::new());
        for error in [
            bindings.unwrap_err(),
            #[cfg(feature = "openrpc")]
            schema.unwrap_err(),
        ] {
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
            assert!(error.to_string().contains("`n`"), "{error}");
        }
        assert_eq!(std::fs::read(&path).unwrap(), previous);
    }
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn optional_flatten_dispatches_without_typescript_bindings() {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;

    #[qubit::rpc_type]
    #[derive(Clone, serde::Deserialize, serde::Serialize)]
    struct Info {
        rate: f32,
    }
    #[qubit::rpc_type]
    #[derive(Clone, serde::Deserialize, serde::Serialize)]
    struct Flat {
        id: u32,
        #[serde(flatten)]
        info: Option<Info>,
    }
    #[qubit::handler(mutation)]
    fn echo(_ctx: (), row: Flat) -> Flat {
        row
    }

    let router = qubit::handlers![echo];
    let (service, _handle) = router.as_rpc(()).into_service();
    let rpc = axum::Router::new().fallback_service(service);
    let plain = router.as_plain_http(());
    for row in [
        json!({"id":3}),
        json!({"id":7,"rate":2}),
        json!({"id":9,"rate":16777217}),
    ] {
        let params = json!([row]);
        let request = json!({"jsonrpc":"2.0","id":1,"method":"echo","params":params});
        for (app, path, body, accept) in [
            (&rpc, "/", &request, "application/json"),
            (&plain, "/echo", &params, "application/json"),
            (
                &plain,
                "/echo",
                &params,
                "application/vnd.qubit.tagged+json",
            ),
        ] {
            let req = Request::post(path)
                .header("content-type", "application/json")
                .header("accept", accept)
                .body(Body::from(body.to_string()))
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            let reply: Value =
                serde_json::from_slice(&to_bytes(res.into_body(), 1024).await.unwrap()).unwrap();
            if row["id"] == 9 {
                assert_eq!(
                    reply.get("error").unwrap_or(&reply)["code"],
                    -32602,
                    "{reply}"
                );
            } else {
                let result = reply.get("result").unwrap_or(&reply);
                assert_eq!(result["id"], row["id"]);
                assert_eq!(
                    result.get("rate").and_then(Value::as_f64),
                    row.get("rate").and_then(Value::as_f64)
                );
            }
        }
    }
    #[cfg(feature = "openrpc")]
    assert_eq!(
        router.openrpc("Test", "1").unwrap()["methods"][0]["name"],
        "echo"
    );
    let err = router
        .as_codegen()
        .generate_type(TypeScript::new())
        .unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    assert!(
        err.to_string().contains("flatten") && err.to_string().contains("Option"),
        "{err}"
    );

    #[qubit::ts]
    #[derive(serde::Serialize)]
    struct Generic<T> {
        #[serde(flatten)]
        info: Option<T>,
    }
    let path = std::env::temp_dir().join(format!("qubit-optional-{}.ts", std::process::id()));
    std::fs::write(&path, "previous").unwrap();
    let err = Router::<()>::new()
        .with_type::<Generic<Info>>()
        .as_codegen()
        .write_type(&path, TypeScript::new())
        .unwrap_err();
    assert!(err.to_string().contains("Info"), "{err}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "previous");
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn float_arguments_are_checked_before_writing() {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    static WRITES: AtomicUsize = AtomicUsize::new(0);
    #[qubit::handler(mutation)]
    fn store(_ctx: (), rows: Page<Vec<Option<Batch>>>, id: u128, rate: f32) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        let row = rows.item[1].as_ref().unwrap();
        format!("{}:{}:{id}:{rate}", row.index, row.amount)
    }
    let router = Router::new().handler(store);
    let (service, _handle) = router.as_rpc(()).into_service();
    let app = axum::Router::new().fallback_service(service);
    let plain = router.as_plain_http(());
    #[cfg(feature = "workers")]
    let worker = router.as_rpc(()).into_unary();
    for (amount, rate, expected) in [
        ("9007199254740993", "1", None),
        ("-9007199254740993", "1", None),
        ("18446744073709551617", "1", None),
        ("1", "1e50", None),
        ("1", "-1e50", None),
        ("1", "3.4028236e38", None),
        ("1e309", "1", None),
        ("1", "16777217", None),
        ("1", "-16777217", None),
        ("1", "9007199254740994", None),
        ("1.25", "16777217e0", Some((1.25, 16777216.))),
        (
            "18446744073709551616",
            "-0",
            Some((18446744073709551616., -0.)),
        ),
        (
            "9007199254740992",
            "16777216",
            Some((9007199254740992., 16777216.)),
        ),
        (
            "-9007199254740994",
            "16777218",
            Some((-9007199254740994., 16777218.)),
        ),
        ("1.25", "3.4028235e38", Some((1.25, f32::MAX))),
        ("1e50", "-3.4028235e38", Some((1e50, f32::MIN))),
        ("-3.5", "0.1", Some((-3.5, 0.1))),
    ] {
        let id = u128::MAX;
        let params = format!(r#"[{{"item":[null,{{"index":7,"amount":{amount}}}]}},{id},{rate}]"#);
        let input = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"store","params":{params}}}"#);
        let check = |before, reply: &str, prefix: &str| {
            assert_eq!(
                WRITES.load(Ordering::SeqCst) - before,
                usize::from(expected.is_some()),
                "{input}: {reply}"
            );
            let value: serde_json::Value = serde_json::from_str(reply).unwrap();
            let result = value.get("result").unwrap_or(&value);
            if let Some((amount, rate)) = expected {
                assert_eq!(
                    result,
                    &format!("{prefix}7:{amount}:{id}:{rate}"),
                    "{input}"
                );
            } else {
                assert_eq!(
                    value.get("error").unwrap_or(&value)["code"],
                    -32602,
                    "{input}"
                );
            }
        };
        #[cfg(feature = "workers")]
        check(
            WRITES.load(Ordering::SeqCst),
            &worker.call(&input).await,
            "",
        );
        for (server, path, body, accept, prefix) in [
            (&app, "/", &input, "application/json", ""),
            (&plain, "/store", &params, "application/json", ""),
            (
                &plain,
                "/store",
                &params,
                "application/vnd.qubit.tagged+json",
                "s",
            ),
        ] {
            let before = WRITES.load(Ordering::SeqCst);
            let req = Request::post(path)
                .header("content-type", "application/json")
                .header("accept", accept)
                .body(Body::from(body.clone()))
                .unwrap();
            let response = server.clone().oneshot(req).await.unwrap();
            let bytes = to_bytes(response.into_body(), 2048).await.unwrap();
            check(before, std::str::from_utf8(&bytes).unwrap(), prefix);
        }
    }
}

#[cfg(feature = "ts-serde-json")]
#[tokio::test]
async fn integer_arguments_are_exact_or_rejected_before_writing() {
    use axum::{body::Body, http::Request};
    use serde_json::{Number, Value};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    static WRITES: AtomicUsize = AtomicUsize::new(0);
    #[qubit::handler(mutation)]
    fn save(_ctx: (), value: Value) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        value.to_string()
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    struct Document {
        #[ts(type = "unknown")]
        raw: Box<serde_json::value::RawValue>,
    }
    #[qubit::handler(mutation)]
    fn document(_ctx: (), doc: Document) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        doc.raw.get().to_owned()
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    struct Extra {
        #[serde(flatten)]
        data: Value,
    }
    #[qubit::handler(mutation)]
    fn extra(_ctx: (), row: Extra) -> String {
        save((), row.data)
    }
    #[qubit::handler(mutation)]
    fn nested(_ctx: (), page: Page<Vec<Option<Number>>>) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        page.item[0].as_ref().unwrap().to_string()
    }
    #[qubit::handler(mutation)]
    fn typed(_ctx: (), signed: i128, unsigned: u128) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        format!("{signed},{unsigned}")
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    #[serde(tag = "kind")]
    enum Payment {
        Json { data: Value },
        Payload(Value),
        Transfer { amount: f32 },
        Refund { amount: f64 },
        Account { id: u64 },
        Quote { id: u64, rate: f32 },
    }
    #[qubit::handler(mutation)]
    fn pay(_ctx: (), payment: Payment) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        match payment {
            Payment::Json { data } | Payment::Payload(data) => data.to_string(),
            Payment::Transfer { amount } => format!("transfer:{amount:.2}"),
            Payment::Refund { amount } => format!("refund:{amount:.2}"),
            Payment::Account { id } => format!("account:{id}"),
            Payment::Quote { id, rate } => format!("quote:{id}:{rate}"),
        }
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    #[serde(untagged)]
    enum Reading {
        Label(String),
        Rate(f32),
    }
    #[qubit::handler(mutation)]
    fn readings(_ctx: (), rows: Vec<Option<Reading>>) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        match rows.into_iter().flatten().next().unwrap() {
            Reading::Label(text) => text,
            Reading::Rate(rate) => format!("{rate:.2}"),
        }
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    struct Rates {
        #[serde(flatten)]
        values: std::collections::BTreeMap<String, f32>,
    }
    #[qubit::handler(mutation)]
    fn rates(_ctx: (), row: Rates) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        format!("{:.2}", row.values["rate"])
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    #[serde(untagged)]
    enum Choice<T> {
        Account { id: u64, owner: String },
        Rates(std::collections::BTreeMap<String, T>),
    }
    #[qubit::handler(mutation)]
    fn choose(_ctx: (), row: Choice<f32>) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        match row {
            Choice::Account { id, owner } => format!("{owner}:{id}"),
            Choice::Rates(values) => format!("rate:{}", values.values().next().unwrap()),
        }
    }
    #[qubit::handler(mutation)]
    fn prices(_ctx: (), row: Choice<f64>) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        match row {
            Choice::Account { id, owner } => format!("{owner}:{id}"),
            Choice::Rates(values) => format!("price:{}", values["id"]),
        }
    }
    #[qubit::handler(mutation)]
    fn sizes(_ctx: (), row: Choice<usize>) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        match row {
            Choice::Account { id, owner } => format!("{owner}:{id}"),
            Choice::Rates(values) => format!("size:{}", values["id"]),
        }
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    struct Ledger {
        id: u64,
        #[serde(flatten)]
        rates: std::collections::BTreeMap<String, f32>,
    }
    #[qubit::handler(mutation)]
    fn ledger(_ctx: (), row: Ledger) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        format!("{}:{}", row.id, row.rates["rate"])
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    struct Rate {
        #[serde(alias = "id")]
        rate: f32,
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    #[serde(untagged)]
    enum Shape {
        Named(Rate),
        Keys(Vec<u64>),
        Key { id: u64 },
    }
    #[qubit::handler(mutation)]
    fn shape(_ctx: (), arg: Shape) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        match arg {
            Shape::Named(row) => format!("rate:{}", row.rate),
            Shape::Keys(ids) => format!("keys:{ids:?}"),
            Shape::Key { id } => format!("key:{id}"),
        }
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    #[serde(tag = "kind")]
    enum Scale {
        Pair { x: f64, y: f64 },
    }
    #[qubit::handler(mutation)]
    fn scale(_ctx: (), row: Scale) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        let Scale::Pair { x, y } = row;
        format!("{x:?}:{y:?}")
    }
    #[qubit::handler(mutation)]
    fn scales(_ctx: (), rows: Page<Vec<Scale>>) -> String {
        scale((), rows.item.into_iter().next().unwrap())
    }
    #[qubit::ts]
    #[derive(serde::Deserialize)]
    #[serde(tag = "kind")]
    enum MixedScale {
        Pair {
            x: f64,
            #[ts(inline)]
            y: f32,
        },
    }
    #[qubit::handler(mutation)]
    fn mixed_scale(_ctx: (), row: MixedScale) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        let MixedScale::Pair { x, y } = row;
        format!("{x:?}:{y:?}")
    }
    #[qubit::handler(mutation)]
    fn order(_ctx: (), row: Quote) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        match row {
            Quote::Order { price, count } => format!("{price}:{count}"),
            Quote::Label(label) => label,
        }
    }
    #[qubit::handler(mutation)]
    fn inline_choice(_ctx: (), row: InlineChoice) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        match row {
            InlineChoice::A { id, n, offset } => format!("{id}:{n}:{offset}"),
            InlineChoice::B(value) => value,
        }
    }
    #[qubit::handler(mutation)]
    fn optional_reading(_ctx: (), row: OptionalReading) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        let OptionalReading::V { id, n, off } = row;
        format!("{id}:{}:{}", n.unwrap(), off.unwrap())
    }
    #[qubit::handler(mutation)]
    fn nested_readings(_ctx: (), row: Readings) -> String {
        WRITES.fetch_add(1, Ordering::SeqCst);
        let Readings::V { id, n, off } = row;
        format!(
            "{id}:{}:{}",
            n.unwrap()[1].unwrap(),
            off.unwrap()[0].unwrap()
        )
    }
    let router = Router::new()
        .handler(save)
        .handler(document)
        .handler(extra)
        .handler(nested)
        .handler(typed)
        .handler(pay)
        .handler(readings)
        .handler(rates)
        .handler(choose)
        .handler(prices)
        .handler(sizes)
        .handler(shape)
        .handler(scale)
        .handler(scales)
        .handler(mixed_scale)
        .handler(order)
        .handler(inline_choice)
        .handler(optional_reading)
        .handler(nested_readings)
        .handler(ledger);
    let (service, _handle) = router.as_rpc(()).into_service();
    let app = axum::Router::new().fallback_service(service);
    let plain = router.as_plain_http(());
    #[cfg(feature = "workers")]
    let worker = router.as_rpc(()).into_unary();
    let precise = Number::from_u128(u128::MAX).is_some();
    let limits = format!("{},{}", i128::MIN, u128::MAX);
    let mut cases = vec![("typed", limits.clone(), Some(limits))];
    for object in [
        r#"{"$serde_json::private::RawValue":"7"}"#,
        r#"{"\u0024serde_json::private::RawValue":"18446744073709551617"}"#,
    ] {
        cases.push(("save", object.into(), None));
        cases.push(("extra", object.into(), None));
        cases.push(("save", format!(r#"{{"rows":[{object}]}}"#), None));
        cases.push(("pay", format!(r#"{{"kind":"Json","data":{object}}}"#), None));
        cases.push((
            "document",
            format!(r#"{{"raw":{object}}}"#),
            Some(object.into()),
        ));
    }
    let number = r#"{"$serde_json::private::Number":"7"}"#;
    cases.push(("save", number.into(), (!precise).then(|| number.into())));
    cases.push((
        "pay",
        r#"{"kind":"Payload","$serde_json::private::RawValue":"7"}"#.into(),
        None,
    ));
    let ordinary = r#"{"label":"$serde_json::private::RawValue"}"#;
    cases.push(("save", ordinary.into(), Some(ordinary.into())));
    cases.push(("extra", ordinary.into(), Some(ordinary.into())));
    let wide = r#"{"$amount":18446744073709551617}"#;
    cases.push(("save", wide.into(), precise.then(|| wide.into())));
    cases.push((
        "document",
        r#"{"raw":[7, 1.25, "text"]}"#.into(),
        Some(r#"[7, 1.25, "text"]"#.into()),
    ));
    for params in [
        "0,7.9",
        "-2e4,0",
        "0,9.007199254740992e+15",
        "2.0,0",
        "0,7E0",
    ] {
        cases.push(("typed", params.to_owned(), None));
    }
    for params in ["-2,7", "-20000,9007199254740993"] {
        cases.push(("typed", params.to_owned(), Some(params.to_owned())));
    }
    for (count, expected) in [
        ("16777217", None),
        ("1e50", None),
        ("16777218", Some("7:16777218")),
    ] {
        cases.push((
            "order",
            format!(r#"{{"price":7,"count":{count}}}"#),
            expected.map(str::to_owned),
        ));
    }
    for (n, expected) in [
        ("16777217", None),
        ("1e50", None),
        ("16777218", Some("16777217:16777218:9")),
    ] {
        cases.push((
            "optional_reading",
            format!(r#"{{"kind":"V","id":16777217,"n":{n},"off":9}}"#),
            expected.map(str::to_owned),
        ));
        cases.push((
            "nested_readings",
            format!(r#"{{"kind":"V","id":16777217,"n":[null,{n}],"off":[9]}}"#),
            expected.map(str::to_owned),
        ));
        cases.push((
            "inline_choice",
            format!(r#"{{"id":16777217,"n":{n},"offset":9}}"#),
            expected.map(str::to_owned),
        ));
    }
    for (method, x, y, expected) in [
        ("scale", "16777217", "7", Some("16777217.0:7.0")),
        ("scale", "1", "1e50", Some("1.0:1e50")),
        ("scale", "9007199254740993", "7", None),
        ("scale", "1", "1e309", None),
        ("mixed_scale", "1", "16777217", None),
        ("mixed_scale", "1", "1e50", None),
        ("mixed_scale", "1", "16777218", Some("1.0:16777218.0")),
    ] {
        let pair = format!(r#"{{"kind":"Pair","x":{x},"y":{y}}}"#);
        if method == "scale" {
            cases.push((
                "scales",
                format!(r#"{{"item":[{pair}]}}"#),
                expected.map(str::to_owned),
            ));
        }
        cases.push((method, pair, expected.map(str::to_owned)));
    }
    for (token, expected) in [
        ("16777217", None),
        ("1e50", None),
        ("16777218", Some("rate:16777218")),
        ("1.25", (!precise).then_some("rate:1.25")),
    ] {
        for arg in [
            format!("[{token}]"),
            format!(r#"{{"id":{token}}}"#),
            format!(r#"{{"rate":{token}}}"#),
        ] {
            cases.push(("shape", arg, expected.map(str::to_owned)));
        }
    }
    cases.push((
        "shape",
        "[18446744073709551615,7]".into(),
        Some("keys:[18446744073709551615, 7]".into()),
    ));
    // A mixed type must fail closed rather than skip checks past the replay budget.
    cases.push((
        "shape",
        serde_json::to_string(&vec![u64::MAX; 1024]).unwrap(),
        None,
    ));
    let unsafe_size = r#"{"id":9007199254740993}"#;
    for (method, params, expected) in [
        ("choose", r#"{"id":16777217}"#, None),
        ("choose", r#"{"id":1e50}"#, None),
        ("choose", r#"{"id":16777217,"owner":1}"#, None),
        ("choose", r#"{"rate":16777217}"#, None),
        ("choose", r#"{"id":16777218}"#, Some("rate:16777218")),
        ("prices", r#"{"id":9007199254740993}"#, None),
        ("prices", r#"{"id":16777217}"#, Some("price:16777217")),
        (
            "choose",
            r#"{"id":18446744073709551615,"owner":"Ada"}"#,
            Some("Ada:18446744073709551615"),
        ),
        (
            "sizes",
            r#"{"id":9007199254740991}"#,
            cfg!(target_pointer_width = "64").then_some("size:9007199254740991"),
        ),
        (
            "sizes",
            unsafe_size,
            cfg!(target_pointer_width = "64").then_some("size:9007199254740993"),
        ),
        (
            "ledger",
            r#"{"id":18446744073709551615,"rate":7}"#,
            Some("18446744073709551615:7"),
        ),
        ("ledger", r#"{"id":7,"rate":16777217}"#, None),
    ] {
        cases.push((method, params.to_owned(), expected.map(str::to_owned)));
    }
    let exact_refund = r#"{"kind":"Refund","amount":9007199254740992}"#;
    for (params, expected) in [
        (exact_refund, Some("refund:9007199254740992.00")),
        (r#"{"kind":"Quote","id":16777217,"rate":16777217}"#, None),
        (
            r#"{"kind":"Quote","id":16777217,"rate":16777218}"#,
            Some("quote:16777217:16777218"),
        ),
        (r#"{"kind":"Transfer","amount":16777217}"#, None),
        (r#"{"amount":1e50,"kind":"Transfer"}"#, None),
        (r#"{"kind":"Refund","amount":9007199254740993}"#, None),
        (
            r#"{"kind":"Json","data":{"rows":[{"id":18446744073709551617}]}}"#,
            None,
        ),
        (
            r#"{"kind":"Transfer","amount":16777218}"#,
            Some("transfer:16777218.00"),
        ),
        (
            r#"{"kind":"Refund","amount":4503599627370496}"#,
            Some("refund:4503599627370496.00"),
        ),
        (
            r#"{"id":18446744073709551615,"kind":"Account"}"#,
            Some("account:18446744073709551615"),
        ),
        (r#"{"kind":"Json","data":{"id":42}}"#, Some(r#"{"id":42}"#)),
        (
            r#"{"kind":"Transfer","amount":1.25}"#,
            (!precise).then_some("transfer:1.25"),
        ),
    ] {
        cases.push(("pay", params.to_owned(), expected.map(str::to_owned)));
    }
    for (token, expected) in [
        ("-16777217", None),
        ("-1e50", None),
        ("16777216", Some("16777216.00")),
    ] {
        cases.push((
            "readings",
            format!("[null,{token}]"),
            expected.map(str::to_owned),
        ));
        cases.push((
            "rates",
            format!(r#"{{"rate":{token}}}"#),
            expected.map(str::to_owned),
        ));
    }
    cases.push((
        "pay",
        r#"{"kind":"Json","data":{"id":9007199254740993}}"#.to_owned(),
        None,
    ));
    for (token, fits) in [
        ("9007199254740993", true),
        ("9007199254740992", true),
        ("-9007199254740993", true),
        ("-9223372036854775809", false),
        ("-9223372036854775808", true),
        ("18446744073709551615", true),
        ("18446744073709551616", false),
        ("18446744073709551617", false),
        ("18446744073709551618", false),
        ("1.25", true),
    ] {
        let exact = fits || precise;
        let field = format!(r#"{{"n":{token}}}"#);
        let object = format!(r#"{{"rows":[null,{{"n":{token}}}]}}"#);
        cases.push(("save", field.clone(), exact.then_some(field)));
        cases.push(("save", token.to_owned(), exact.then(|| token.to_owned())));
        cases.push(("save", object.clone(), exact.then_some(object)));
        cases.push((
            "nested",
            format!(r#"{{"item":[{token}]}}"#),
            exact.then(|| token.to_owned()),
        ));
    }
    for (method, params, expected) in cases {
        let input =
            format!(r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":[{params}]}}"#);
        let check = |before, reply: &str| {
            assert_eq!(
                WRITES.load(Ordering::SeqCst),
                before + usize::from(expected.is_some()),
                "{input}: {reply}"
            );
            let reply: Value = serde_json::from_str(reply).unwrap();
            if let Some(value) = &expected {
                assert_eq!(reply["result"], value.as_str(), "{input}");
            } else {
                assert_eq!(reply["error"]["code"], -32602, "{input}");
            }
        };
        let before = WRITES.load(Ordering::SeqCst);
        let req = Request::post("/")
            .header("content-type", "application/json")
            .body(Body::from(input.clone()))
            .unwrap();
        let response = app.clone().oneshot(req).await.unwrap();
        let bytes = axum::body::to_bytes(response.into_body(), 2048)
            .await
            .unwrap();
        check(before, std::str::from_utf8(&bytes).unwrap());
        #[cfg(feature = "workers")]
        check(WRITES.load(Ordering::SeqCst), &worker.call(&input).await);
        for (accept, prefix) in [
            ("application/json", ""),
            ("application/vnd.qubit.tagged+json", "s"),
        ] {
            let before = WRITES.load(Ordering::SeqCst);
            let req = Request::post(format!("/{method}"))
                .header("content-type", "application/json")
                .header("accept", accept)
                .body(Body::from(format!("[{params}]")))
                .unwrap();
            let response = plain.clone().oneshot(req).await.unwrap();
            let status = response.status();
            let bytes = axum::body::to_bytes(response.into_body(), 2048)
                .await
                .unwrap();
            let reply: Value = serde_json::from_slice(&bytes).unwrap();
            // Tagged HTTP excludes unsafe usize. With arbitrary precision,
            // even an exact refund's e0 marker would buffer as a private map.
            let expected = expected.as_ref().filter(|_| {
                prefix.is_empty()
                    || !(method == "sizes" && params == unsafe_size
                        || precise && params == exact_refund)
            });
            assert_eq!(
                WRITES.load(Ordering::SeqCst) - before,
                usize::from(expected.is_some()),
                "{accept} {input}: {reply}"
            );
            if let Some(value) = expected {
                assert_eq!(status, 200);
                assert_eq!(reply, format!("{prefix}{value}"), "{accept} {input}");
            } else {
                assert_eq!(status, 400);
                assert_eq!(reply["code"], -32602);
            }
        }
    }
}

#[tokio::test]
async fn nonfinite_results_are_errors_not_null() {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;

    #[qubit::handler(query)]
    fn nan() -> f64 {
        f64::NAN
    }
    #[qubit::handler(query)]
    async fn nested() -> Page<Vec<Option<f32>>> {
        Page {
            item: vec![None, Some(f32::NEG_INFINITY)],
        }
    }
    #[qubit::handler(query)]
    fn infinite() -> qubit::QubitResult<f64> {
        Ok(f64::INFINITY)
    }
    #[derive(Clone, ts_rs::TS)]
    struct Missing(f64);
    impl serde::Serialize for Missing {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            assert!(self.0.is_nan());
            s.serialize_none()
        }
    }
    #[qubit::handler(query)]
    fn valid() -> (Option<f64>, Missing, f32, u128) {
        (None, Missing(f64::NAN), 1.25, u128::MAX)
    }
    let router = Router::new()
        .handler(nan)
        .handler(nested)
        .handler(infinite)
        .handler(valid);
    let module = router.as_rpc(()).into_module();
    let app = router.as_plain_http(());
    #[cfg(feature = "workers")]
    let worker = router.as_rpc(()).into_unary();
    let error = json!({"code":-32603,"message":"Cannot serialize a non-finite number as JSON"});
    for method in ["nan", "nested", "infinite", "valid"] {
        let request = json!({"jsonrpc":"2.0","id":3,"method":method,"params":[]});
        let (raw, _) = module
            .raw_json_request(&request.to_string(), 1)
            .await
            .unwrap();
        #[cfg(feature = "workers")]
        assert_eq!(worker.call(&request.to_string()).await, raw.get());
        let valid = format!("[null,null,1.25,{}]", u128::MAX);
        if method == "valid" {
            assert!(raw.get().contains(&valid), "{raw}");
        } else {
            assert_eq!(
                serde_json::from_str::<Value>(raw.get()).unwrap(),
                json!({"jsonrpc":"2.0","id":3,"error":error})
            );
        }
        for accept in ["application/json", "application/vnd.qubit.tagged+json"] {
            let req = Request::get(format!("/{method}"))
                .header("accept", accept)
                .body(Body::empty())
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            let status = res.status();
            let body = to_bytes(res.into_body(), 1024).await.unwrap();
            if method == "valid" {
                assert_eq!(status, 200);
                let expected = if accept == "application/json" {
                    valid.clone()
                } else {
                    format!(r#"[null,null,1.25,"i{}"]"#, u128::MAX)
                };
                assert_eq!(body.as_ref(), expected.as_bytes());
            } else {
                assert_eq!(status, 500, "{method} {accept}: {body:?}");
                assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), error);
            }
        }
    }
}

#[cfg(feature = "workers")]
#[tokio::test]
async fn unary_dispatch_excludes_both_stream_methods() {
    use serde_json::{Value, json};

    #[qubit::handler(subscription)]
    fn updates() -> impl futures::Stream<Item = u32> {
        futures::stream::iter([1])
    }

    let module = Router::new()
        .handler(qubit::worker_handler!(updates))
        .handler(qubit::worker_handler!(cool_handler))
        .as_rpc(())
        .into_unary();

    for method in ["updates", "updates_unsub", "cool_handler"] {
        let request = json!({"jsonrpc":"2.0", "id":"req", "method":method, "params":[]});
        let reply: Value = serde_json::from_str(&module.call(&request.to_string()).await).unwrap();
        assert_eq!(reply["id"], "req");
        if method == "cool_handler" {
            assert_eq!(reply["result"], 123);
        } else {
            assert_eq!(reply["error"]["code"], -32601);
        }
    }
}

#[qubit::handler(query)]
fn cool_handler() -> u32 {
    123
}

#[qubit::handler(query, name = "api.ping")]
fn ping() -> bool {
    true
}

#[tokio::test]
async fn native_http_classifies_the_complete_json_body() {
    use axum::{
        body::{Body, Bytes},
        http::Request,
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;

    let (service, _handle) = Router::new().handler(ping).as_rpc(()).into_service();
    let app = axum::Router::new().fallback_service(service);
    let call = r#"{"jsonrpc":"2.0","method":"api.ping","id":7}"#;
    let success = json!({"jsonrpc":"2.0","id":7,"result":true});
    for (chunks, expected) in [
        (vec![format!("{}{call}", " ".repeat(160))], success.clone()),
        (
            vec!["\r\n".into(), "\t ".into(), format!("[{call}]")],
            json!([success]),
        ),
        (vec!["true".into()], json!(-32600)),
        (vec!["null".into()], json!(-32600)),
        (vec!["-2.5".into()], json!(-32600)),
        (vec![r#""hello""#.into()], json!(-32600)),
        (vec!["true".into(), "!".into()], json!(-32700)),
        (vec!["  ".into()], json!(-32700)),
        (vec![format!("[{call},")], json!(-32700)),
    ] {
        let body = Body::from_stream(futures::stream::iter(
            chunks
                .into_iter()
                .map(|chunk| Ok::<_, std::convert::Infallible>(Bytes::from(chunk))),
        ));
        let request = Request::post("/")
            .header("content-type", "application/json")
            .body(body)
            .unwrap();
        let reply = app.clone().oneshot(request).await.unwrap();
        let body = axum::body::to_bytes(reply.into_body(), 2048).await.unwrap();
        let reply = serde_json::from_slice::<Value>(&body).unwrap();
        if expected.is_number() {
            assert_eq!(reply["error"]["code"], expected);
            assert_eq!(reply.get("id"), Some(&Value::Null));
        } else {
            assert_eq!(reply, expected);
        }
    }
}

#[tokio::test]
async fn native_http_counts_whitespace_toward_the_body_limit() {
    use axum::{
        body::{Body, Bytes},
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    let (service, _handle) = Router::new().handler(ping).as_rpc(()).into_service();
    let app = axum::Router::new().fallback_service(service);
    let call = Bytes::from_static(br#"{"jsonrpc":"2.0","method":"api.ping","id":7}"#);
    let padding = Bytes::from(vec![b' '; 10 * 1024 * 1024 - call.len()]);
    let oversized = Request::post("/")
        .header("content-type", "application/json")
        .header("content-length", 10 * 1024 * 1024 + 1)
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(oversized).await.unwrap().status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
    for (extra, expected) in [("", StatusCode::OK), (" ", StatusCode::PAYLOAD_TOO_LARGE)] {
        let chunks = [
            padding.clone(),
            call.clone(),
            Bytes::from_static(extra.as_bytes()),
        ];
        let body = Body::from_stream(futures::stream::iter(
            chunks.map(Ok::<_, std::convert::Infallible>),
        ));
        let request = Request::post("/")
            .header("content-type", "application/json")
            .body(body)
            .unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            expected
        );
    }
}

#[tokio::test]
async fn request_ids_round_trip_without_confusing_invalid_ids_and_notifications() {
    use axum::{body::Body, http::Request};
    use serde_json::{Value, json};
    use tower::ServiceExt;

    let router = Router::new().handler(ping);
    let (service, _handle) = router.as_rpc(()).into_service();
    let app = axum::Router::new().fallback_service(service);
    #[cfg(feature = "workers")]
    let worker = router.as_rpc(()).into_unary();
    let call = |id: Value| json!({"jsonrpc":"2.0","method":"api.ping","id":id});
    let invalid =
        json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Invalid request"}});
    let batch = json!([
        call(json!(-1)), {"jsonrpc":"2.0","method":"api.ping"},
        {"jsonrpc":"2.0","method":"missing","id":i64::MIN}, call(json!(1)),
        call(json!(null)), call(json!(false)), call(json!("-1")),
        call(json!([])), call(json!({})), call(json!(1.5)),
        {"jsonrpc":"2.0","method":42,"id":1}, {"jsonrpc":"2.0","method":42,"id":-1},
        call(json!(u64::MAX))
    ]);
    let expected = json!([
        {"jsonrpc":"2.0","id":-1,"result":true},
        {"jsonrpc":"2.0","id":i64::MIN,"error":{"code":-32601,"message":"Method not found"}},
        {"jsonrpc":"2.0","id":1,"result":true},
        {"jsonrpc":"2.0","id":null,"result":true}, invalid,
        {"jsonrpc":"2.0","id":"-1","result":true}, invalid, invalid, invalid,
        invalid, invalid, {"jsonrpc":"2.0","id":u64::MAX,"result":true}
    ]);
    // Construct the wire token directly: json!(-0) would already be zero.
    let raw = |id| format!(r#"{{"jsonrpc":"2.0","method":"api.ping","id":{id}}}"#);
    let zero = json!({"jsonrpc":"2.0","id":0,"result":true});
    for (input, expected) in [
        (
            r#"{"jsonrpc":"2.0","method":42,"id":-1}"#.into(),
            invalid.clone(),
        ),
        (
            r#"{"jsonrpc":"2.0","method":42,"id":1}"#.into(),
            invalid.clone(),
        ),
        (
            r#"{"jsonrpc":"1.0","method":"api.ping","id":"x"}"#.into(),
            invalid.clone(),
        ),
        (r#"{"jsonrpc":"2.0","id":0}"#.into(), invalid.clone()),
        (r#"{"jsonrpc":"2.0","method":42}"#.into(), invalid.clone()),
        (raw("-0"), zero.clone()),
        (raw("0"), zero),
        (
            raw(r#""-0""#),
            json!({"jsonrpc":"2.0","id":"-0","result":true}),
        ),
        (raw("-0.0"), invalid.clone()),
        (raw("-0e0"), invalid.clone()),
        (raw("-9223372036854775809"), invalid.clone()),
        (raw("-1"), json!({"jsonrpc":"2.0","id":-1,"result":true})),
        (
            call(json!(i64::MIN)).to_string(),
            json!({"jsonrpc":"2.0","id":i64::MIN,"result":true}),
        ),
        (
            json!({"jsonrpc":"2.0","method":"api.ping","id":-7,"params":null}).to_string(),
            json!({"jsonrpc":"2.0","id":-7,"error":{"code":-32602,"message":"Invalid params"}}),
        ),
        (raw("false"), invalid),
        (batch.to_string(), expected),
    ] {
        #[cfg(feature = "workers")]
        assert_eq!(
            serde_json::from_str::<Value>(&worker.call(&input).await).unwrap(),
            expected
        );
        let request = Request::post("/")
            .header("content-type", "application/json")
            .body(Body::from(input))
            .unwrap();
        let reply = app.clone().oneshot(request).await.unwrap();
        let body = axum::body::to_bytes(reply.into_body(), 2048).await.unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), expected);
    }
}

#[tokio::test]
async fn http_notification_ack_preserves_request_extensions() {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    #[derive(Clone, Debug, PartialEq)]
    struct Tag(u32);

    let (service, _handle) = Router::new().handler(ping).as_rpc(()).into_service();
    let request = Request::post("/")
        .header("content-type", "application/json")
        .extension(Tag(37))
        .body(Body::from(r#"{"jsonrpc":"2.0","method":"api.ping"}"#))
        .unwrap();
    let reply = axum::Router::new()
        .fallback_service(service)
        .oneshot(request)
        .await
        .unwrap();
    assert_eq!(reply.extensions().get::<Tag>(), Some(&Tag(37)));
    assert_eq!(reply.status(), http::StatusCode::NO_CONTENT);
    assert!(
        axum::body::to_bytes(reply.into_body(), 1024)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn raw_jsonrpsee_module_requires_explicit_empty_params() {
    use serde_json::{Value, json};
    let module = Router::new()
        .handler(ping)
        .handler(lookup)
        .as_rpc(())
        .into_module();
    for (method, params, valid) in [
        ("api.ping", None, false),
        ("api.ping", Some(Value::Null), false),
        ("api.ping", Some(json!([])), true),
        ("api.ping", Some(json!([1])), false),
        ("lookup", None, false),
    ] {
        let mut req = json!({"jsonrpc":"2.0", "id":1, "method":method});
        if let Some(params) = params {
            req["params"] = params;
        }
        let (response, _) = module.raw_json_request(&req.to_string(), 1).await.unwrap();
        let response: Value = serde_json::from_str(response.get()).unwrap();
        if valid {
            assert_eq!(response["result"], true);
        } else {
            assert_eq!(response["error"]["code"], -32602);
        }
    }
}

#[qubit::handler(query)]
fn lookup(_ctx: (), page: Option<Page<String>>) -> (Option<Page<String>>, bool) {
    let found = page.is_some();
    (page, found)
}

#[qubit::handler(mutation)]
fn flags(
    _ctx: (),
    values: std::collections::BTreeMap<bool, String>,
) -> std::collections::BTreeMap<bool, String> {
    values
}

#[test]
#[ignore = "requires TypeScript and a built workspace client"]
fn strict_map_bindings() {
    use std::collections::BTreeMap;

    #[derive(Clone, serde::Serialize, ts_rs::TS)]
    struct Index<K>(BTreeMap<K, String>);
    #[derive(serde::Serialize, ts_rs::TS)]
    struct K(u64);
    #[derive(serde::Serialize, ts_rs::TS)]
    struct Named(BTreeMap<K, String>);

    #[qubit::rpc_type]
    #[derive(Clone, serde::Deserialize, serde::Serialize)]
    struct Generic<T> {
        name: String,
        #[serde(flatten)]
        values: BTreeMap<String, T>,
    }
    #[qubit::ts]
    #[derive(Clone, serde::Deserialize, serde::Serialize)]
    struct Quoted {
        #[serde(rename = "abc\"xyz")]
        title: String,
        #[serde(rename = "path\\key")]
        path: String,
        #[serde(rename = "")]
        empty: String,
    }
    #[qubit::ts]
    #[derive(serde::Serialize)]
    struct Scoped<Array> {
        /// Array<string> is part of the wire name.
        #[serde(rename = "Array<string>")]
        item: Array,
        values: Vec<u32>,
        #[serde(rename = "", skip_serializing_if = "Option::is_none")]
        empty: Option<Array>,
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    struct Key<T>(T);
    #[qubit::ts]
    #[derive(serde::Serialize)]
    struct Defaults<T = Vec<(u32, String)>, Array = String> {
        items: T,
        values: Vec<Array>,
    }
    #[qubit::ts(rename = "User")]
    #[derive(serde::Serialize)]
    struct Person {
        id: u32,
    }
    #[qubit::ts]
    #[derive(serde::Serialize)]
    struct Local<User> {
        value: User,
    }
    #[qubit::ts(rename = "$Book_2")]
    #[derive(serde::Serialize)]
    #[serde(rename = "book-record")]
    struct Book<T> {
        #[serde(rename = "book-title")]
        title: T,
    }
    #[qubit::ts(rename = "ספר")]
    #[derive(serde::Serialize)]
    struct Library(Book<String>);
    #[qubit::handler(query)]
    fn properties(_ctx: (), input: Generic<String>, quoted: Quoted) -> (Generic<String>, Quoted) {
        (input, quoted)
    }
    #[qubit::ts]
    #[derive(serde::Serialize)]
    struct ScalarKeys {
        text: BTreeMap<Key<String>, String>,
        wide: BTreeMap<Key<u64>, String>,
        flags: BTreeMap<Key<bool>, String>,
    }
    #[qubit::ts(rename = "key")]
    #[derive(serde::Serialize, Ord, PartialOrd, Eq, PartialEq)]
    enum MapKey {
        Red,
        Blue,
    }
    #[qubit::ts(rename = "key_")]
    #[derive(serde::Serialize)]
    struct Active(bool);
    #[qubit::ts]
    #[derive(serde::Serialize)]
    struct Keyed {
        counts: BTreeMap<MapKey, u32>,
        names: BTreeMap<String, MapKey>,
        other: BTreeMap<String, Active>,
    }
    let keyed = serde_json::to_string(&Keyed {
        counts: BTreeMap::from([(MapKey::Red, 3)]),
        names: BTreeMap::from([("sample".into(), MapKey::Blue)]),
        other: BTreeMap::from([("active".into(), Active(true))]),
    })
    .unwrap();
    #[qubit::ts]
    #[derive(serde::Serialize)]
    struct Matching {
        #[serde(flatten)]
        first: BTreeMap<String, u32>,
        #[serde(flatten)]
        second: BTreeMap<Key<String>, Key<u32>>,
    }
    #[qubit::ts]
    #[derive(serde::Serialize)]
    struct Disjoint {
        #[serde(rename = "true")]
        enabled: String,
        #[serde(rename = "01")]
        label: String,
        boolean: bool,
        #[serde(flatten)]
        labels: BTreeMap<bool, String>,
        #[serde(flatten)]
        counts: BTreeMap<u32, u32>,
    }

    #[derive(Clone, serde::Serialize, ts_rs::TS)]
    struct Flag(bool);
    #[derive(Clone, serde::Deserialize, serde::Serialize, ts_rs::TS)]
    enum Color {
        Red,
        Blue,
    }
    #[derive(Clone, serde::Serialize, ts_rs::TS)]
    struct Shade(Color);
    #[derive(Clone, serde::Serialize, ts_rs::TS)]
    struct Sparse {
        aliases: BTreeMap<Flag, String>,
        colors: BTreeMap<Color, String>,
        shades: BTreeMap<Shade, String>,
        generic: Index<bool>,
        palette: Index<Color>,
    }

    #[qubit::handler(query)]
    fn labels() -> Index<String> {
        Index(BTreeMap::new())
    }

    #[derive(Clone, serde::Deserialize, serde::Serialize, ts_rs::TS)]
    struct Totals {
        count: u64,
        #[serde(flatten)]
        extra: BTreeMap<String, u64>,
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    struct OnlyMap {
        #[serde(flatten)]
        values: BTreeMap<String, u64>,
    }
    #[derive(serde::Deserialize, ts_rs::TS)]
    struct Nested {
        name: String,
        values: BTreeMap<String, u64>,
    }
    #[qubit::handler(mutation)]
    fn totals(_ctx: (), mut input: Totals, other: OnlyMap, nested: Nested) -> Totals {
        input.extra.extend(other.values);
        input.extra.insert(nested.name, nested.values.len() as u64);
        input
    }

    let router = Router::<()>::new()
        .handler(labels)
        .handler(properties)
        .handler(variants)
        .handler(account_fields)
        .handler(tagged)
        .handler(totals)
        .handler(flags)
        .with_type::<NestedRecord>()
        .with_type::<ScalarKeys>()
        .with_type::<Keyed>()
        .with_type::<Scoped<String>>()
        .with_type::<Defaults>()
        .with_type::<Local<Person>>()
        .with_type::<Local<String>>()
        .with_type::<Library>()
        .with_type::<Matching>()
        .with_type::<Disjoint>()
        .with_type::<Sparse>();
    let path = format!("target/map-scope-{}.mts", std::process::id());
    std::fs::create_dir_all("target").unwrap();
    for export in [false, true] {
        let mut codegen = router.as_codegen();
        if export {
            codegen = codegen.with_type::<K>().with_type::<Named>();
        }
        let mut bindings = codegen
            .generate_type(
                TypeScript::new()
                    .without_ts_nocheck()
                    .with_client_import("../packages/client/dist/index.js"),
            )
            .unwrap();
        assert!(!bindings.contains("@ts-nocheck"));
        bindings.push_str(&format!("\nconst keyed: Keyed = {keyed};\n"));
        bindings.push_str("\ndeclare const api: QubitServer; export const label: string | undefined = (await api.labels.query()).title;\n");
        bindings.push_str(r#"
            import { build_client, http, plain_http } from "../packages/client/dist/index.js";
            const rpc = build_client<QubitServer>(http("/rpc"));
            const plain = build_client<QubitServer>(plain_http("/plain"));
            const nestedRecord: NestedRecord = { label: 'ok', n: 7 };
            nestedRecord.n.toFixed();
            // @ts-expect-error The flattened number is required.
            const incomplete: NestedRecord = { label: 'missing' };
            const reply = await rpc.tagged.query({ value: 7 });
            const tag: 'wire-name' = reply.kind;
            const plainReply: ValidName = await plain.tagged.query({ value: 7 });
            // @ts-expect-error The declaration name is not a wire discriminator.
            const wrongTag: ValidName = { kind: 'ValidName', value: 7 };
            // @ts-expect-error Rust rejects the serialized tag as an unknown request key.
            await rpc.tagged.query({ kind: 'wire-name', value: 7 });
            // @ts-expect-error Replies require the serialized tag.
            const missingTag: ValidName = { value: 7 };
            keyed.counts.Blue?.toFixed();
            // @ts-expect-error The key enum has no Green variant.
            keyed.counts.Green;
            // @ts-expect-error A string map must still contain enum values.
            keyed.names.sample = 'Green';
            const local: Local<string> = { value: 'me' };
            const person: Local<User> = { value: { id: 2 } };
            const book: $Book_2<string> = { 'book-title': 'Title' };
            const library: ספר = book;
            library['book-title'].toUpperCase();
            local.value.toUpperCase();
            person.value.id.toFixed();
            const status: External = 'in_Progress';
            const account = await rpc.account_fields.mutate({ userID: 'a', 'as-is': 'b', changes: [
                { Added: { 'userID-code': 'c' } }, { Edited: { userIDCode: 'd', 'as-is': 'e' } }
            ] });
            account.userID.toUpperCase();
            // @ts-expect-error Serde snake_case leaves field names unchanged.
            account.user_i_d;
            // @ts-expect-error Serde preserves the underscore.
            const incorrect: External = 'inProgress';
            await rpc.variants.mutate(['a\\b', { 'say"hi': 'v' }, { kind: 'line\n\r\t', text: 'v' }, { 'tag\\b': '\b\f\u00007', 'data\\n': 'v' }]);
            // @ts-expect-error A backspace is not a literal backslash followed by b.
            const wrong: External = 'a\b';
            const quoted = { 'abc"xyz': 'title', 'path\\key': 'value', '': 'empty' };
            const [record, fields] = await rpc.properties.query({ name: 'n', extra: 'v' }, quoted);
            record.name.toUpperCase();
            record.extra?.toUpperCase();
            fields['abc"xyz'].toUpperCase();
            fields['path\\key'].toUpperCase();
            fields[''].toUpperCase();
            // @ts-expect-error The empty key is required.
            const missing: Quoted = { 'abc"xyz': 'title', 'path\\key': 'value' };
            const scoped: Scoped<string> = { 'Array<string>': 'item', values: [1] };
            scoped[''] = scoped['Array<string>'].toUpperCase();
            scoped.values.push(2);
            // @ts-expect-error The parameter only controls the item and optional empty key.
            scoped.values.push('wrong');
            const defaults: Defaults = { items: [[1, 'a']], values: ['b'] };
            // @ts-expect-error Array defaults to string, not number.
            defaults.values.push(1);
            const custom: Defaults<number, boolean> = { items: 1, values: [true] };
            // @ts-expect-error The concrete flattened map requires string values.
            await rpc.properties.query({ name: 'n', extra: 1 }, quoted);
            // @ts-expect-error The quote is part of the wire name.
            fields.abcxyz;
            const matching: Matching = { x: 2, y: 3 };
            matching.y?.toFixed();
            // @ts-expect-error Both maps require numeric entries.
            const mixed: Matching = { x: 2, y: 'hi' };
            const disjoint: Disjoint = { true: 'yes', false: 'no', '01': 'one', boolean: true, 7: 2 };
            disjoint.true?.toUpperCase();
            disjoint[7]?.toFixed();
            const scalar: ScalarKeys = { text: { abc: 'a' }, wide: { '18446744073709551615': 'b' }, flags: { true: 'yes' } };
            scalar.text.abc?.toUpperCase();
            scalar.wide['18446744073709551615']?.toUpperCase();
            scalar.flags.false?.toUpperCase();
            // @ts-expect-error A wrapped boolean is still a finite key.
            scalar.flags.other;
            const args = [{ count: 1n, extra: 2n }, { total: 3n }, { name: "n", values: { n: 4n } }] as const;
            export const total: number | bigint | undefined = (await rpc.totals.mutate(...args)).extra;
            export const exact: bigint = (await plain.totals.mutate(...args)).count;
            const sparse: Sparse = { aliases: { true: "on" }, colors: {}, shades: {}, generic: {}, palette: { Red: "red" } };
            sparse.aliases.true?.toUpperCase();
            // @ts-expect-error An alias does not require both boolean keys.
            sparse.aliases.false.toUpperCase();
            // @ts-expect-error A generic map can omit a boolean key.
            sparse.generic.true.toUpperCase();
            // @ts-expect-error Generic enum keys can also be absent.
            sparse.palette.Blue.toUpperCase();
            // @ts-expect-error A newtype around an enum is still sparse.
            sparse.shades.Red.toUpperCase();
            // @ts-expect-error Optional keys must still belong to the enum.
            sparse.colors.Green;
            const empty = await rpc.flags.mutate({});
            const partial = await plain.flags.mutate({ true: "on" });
            // @ts-expect-error JSON-RPC does not supply missing entries.
            empty.true.toUpperCase();
            // @ts-expect-error Neither does plain HTTP.
            partial.false.toUpperCase();
            // @ts-expect-error An entry, when present, is a string.
            await rpc.flags.mutate({ true: 42 });
            // @ts-expect-error Dynamic entries still require integers.
            await rpc.totals.mutate({ count: 1, invalid: "text" }, {}, args[2]);
            // @ts-expect-error The plain client still requires bigint entries.
            await plain.totals.mutate({ count: 1n, invalid: 2 }, {}, args[2]);
        "#);
        if export {
            bindings.push_str("declare const named: Named; export const id: string | undefined = named['18446744073709551615'];\n");
        }
        std::fs::write(&path, &bindings).unwrap();
        let status = std::process::Command::new("node")
            .args([
                "packages/client/node_modules/typescript/bin/tsc",
                "--strict",
                "--noUncheckedIndexedAccess",
                "--noEmit",
                "--module",
                "esnext",
                "--moduleResolution",
                "bundler",
                "--target",
                "es2022",
                &path,
            ])
            .status()
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(status.success(), "{bindings}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires TypeScript and a built workspace client"]
async fn strict_typescript_bindings() {
    use std::collections::{BTreeMap, HashMap};

    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    struct RawReply {
        #[ts(type = "unknown")]
        raw: Box<serde_json::value::RawValue>,
    }
    #[qubit::handler(query)]
    fn raw_reply(_ctx: (), id: u64) -> RawReply {
        RawReply {
            raw: serde_json::value::RawValue::from_string(format!(
                r#"{{"values":[{id},-{id},9007199254740991,1.25,1e20,"i7"]}}"#
            ))
            .unwrap(),
        }
    }

    #[qubit::ts]
    #[derive(Clone, serde::Serialize, serde::Deserialize)]
    struct EscapedIds {
        #[serde(rename = "a\"b")]
        quoted: u64,
        #[serde(rename = "path\\key")]
        path: u64,
        #[serde(rename = "[a\\\"b]")]
        bracketed: u64,
        #[serde(rename = "user's\"id")]
        owner: u64,
    }

    #[qubit::handler(mutation)]
    fn escaped_ids(_ctx: (), ids: EscapedIds) -> EscapedIds {
        ids
    }

    #[qubit::ts]
    #[derive(Clone, serde::Serialize, PartialEq, Eq, Hash)]
    struct AccountId(i64);

    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    struct Index<K>(BTreeMap<K, u64>);

    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    struct Ledger {
        rows: Vec<HashMap<AccountId, u64>>,
        index: Index<u128>,
        offsets: Vec<Index<isize>>,
        #[serde(rename = "{ [key in bigint]: bigint }")]
        label: String,
    }

    #[qubit::handler(query)]
    fn ledger(_ctx: (), names: BTreeMap<u64, String>) -> Ledger {
        Ledger {
            rows: vec![HashMap::from([(AccountId(i64::MIN), u64::MAX)])],
            index: Index(BTreeMap::from([(u128::MAX, u64::MAX)])),
            offsets: vec![Index(BTreeMap::from([(isize::MIN + 1, u64::MAX), (-7, 7)]))],
            label: names[&u64::MAX].clone(),
        }
    }

    #[qubit::handler(query)]
    fn positions(_ctx: (), entries: BTreeMap<usize, u32>) -> BTreeMap<usize, u32> {
        entries
    }

    #[qubit::handler(query)]
    fn numbers() -> Vec<u32> {
        vec![3, 7]
    }

    #[qubit::ts]
    #[derive(Clone, serde::Deserialize, serde::Serialize)]
    struct Point {
        x: u32,
        y: u32,
    }
    #[qubit::handler(mutation)]
    fn points(_ctx: (), point: Point, others: Page<Vec<Point>>) -> (Point, Page<Vec<Point>>) {
        (point, others)
    }

    static ORDER_WRITES: AtomicUsize = AtomicUsize::new(0);
    #[qubit::handler(mutation)]
    fn order(_ctx: (), row: Quote) -> Quote {
        ORDER_WRITES.fetch_add(1, Ordering::SeqCst);
        row
    }
    #[qubit::rpc_type]
    #[derive(Clone, serde::Deserialize, serde::Serialize)]
    struct Position {
        price: f64,
        #[ts(rename = "count", type = "number")]
        #[serde(rename = "count")]
        offset: Offset,
    }
    #[qubit::handler(query)]
    fn position(_ctx: (), row: Position) -> Position {
        row
    }
    static CHOICE_WRITES: AtomicUsize = AtomicUsize::new(0);
    #[qubit::handler(mutation)]
    fn replay_choice(_ctx: (), row: InlineChoice) -> InlineChoice {
        CHOICE_WRITES.fetch_add(1, Ordering::SeqCst);
        row
    }
    static READING_WRITES: AtomicUsize = AtomicUsize::new(0);
    #[qubit::handler(mutation)]
    fn reading(_ctx: (), row: OptionalReading) -> OptionalReading {
        READING_WRITES.fetch_add(1, Ordering::SeqCst);
        row
    }
    #[qubit::handler(query)]
    fn samples(_ctx: (), row: Readings) -> Readings {
        row
    }

    #[qubit::handler(query)]
    fn wide() -> u64 {
        7
    }

    #[qubit::handler(query)]
    fn size(_ctx: (), offset: u32) -> usize {
        usize::MAX - offset as usize
    }

    #[qubit::handler(mutation)]
    fn echo_size(_ctx: (), n: usize) -> usize {
        n
    }

    #[qubit::handler(query)]
    fn offsets(_ctx: (), n: isize, page: Page<Vec<(usize, isize)>>) -> Page<Vec<(usize, isize)>> {
        assert_eq!(n, page.item[0].1);
        page
    }

    #[qubit::handler(mutation)]
    fn narrow(_ctx: (), count: u32, n: usize, fraction: f64) -> u32 {
        assert_eq!(n, usize::MAX);
        assert_eq!(fraction, 1.25);
        count
    }

    use std::sync::atomic::{AtomicUsize, Ordering};
    static BATCH_WRITES: AtomicUsize = AtomicUsize::new(0);
    static ID_WRITES: AtomicUsize = AtomicUsize::new(0);
    static WIDE_WRITES: AtomicUsize = AtomicUsize::new(0);
    #[qubit::handler(mutation)]
    fn save_wide(_ctx: (), value: u128) -> u128 {
        WIDE_WRITES.fetch_add(1, Ordering::SeqCst);
        value
    }
    #[qubit::handler(mutation)]
    fn save_id(_ctx: (), id: Wrapper<u64>) -> Wrapper<u64> {
        ID_WRITES.fetch_add(1, Ordering::SeqCst);
        id
    }
    #[qubit::handler(mutation)]
    fn batch(_ctx: (), row: Batch) -> String {
        BATCH_WRITES.fetch_add(1, Ordering::SeqCst);
        format!("{}:{}", row.index, row.amount)
    }

    #[cfg(feature = "ts-serde-json")]
    #[qubit::handler(query)]
    fn json_echo(_ctx: (), value: serde_json::Value) -> serde_json::Value {
        value
    }

    #[qubit::ts]
    #[derive(Clone, serde::Serialize, serde::Deserialize)]
    struct Counts {
        small: u32,
        #[ts(inline)]
        total: usize,
    }

    #[qubit::handler(query)]
    fn counts(_ctx: (), input: Counts) -> Counts {
        input
    }

    #[qubit::handler(query)]
    fn echo(_ctx: (), value: u64) -> u64 {
        value
    }

    #[qubit::handler(mutation)]
    fn round_trip(_ctx: (), page: Page<Vec<i64>>) -> Page<Vec<i64>> {
        page
    }

    #[qubit::handler(subscription)]
    fn watch(_ctx: (), size: usize, id: u64) -> impl futures::Stream<Item = Page<(usize, u64)>> {
        futures::stream::iter([Page { item: (size, id) }])
    }

    #[qubit::handler(mutation)]
    fn set_type(_ctx: (), r#type: u32, label: String) -> String {
        format!("{label}:{type}")
    }

    #[qubit::handler(query)]
    fn query() -> String {
        "query handler".into()
    }

    #[qubit::handler(query)]
    fn constructor() -> String {
        "constructor handler".into()
    }

    #[qubit::ts]
    #[derive(serde::Serialize)]
    #[ts(rename = "Array")]
    struct Shadow<T> {
        item: T,
    }

    let router = Router::new()
        .nest(
            "catalog",
            Router::new()
                .handler(lookup)
                .handler(query)
                .handler(constructor)
                .nest(
                    "mutate",
                    Router::new().nest("subscribe", Router::new().handler(set_type)),
                ),
        )
        .nest(
            "archive",
            Router::new().nest("query", Router::new().handler(query)),
        )
        .handler(numbers)
        .handler(points)
        .handler(order)
        .handler(position)
        .handler(replay_choice)
        .handler(reading)
        .handler(samples)
        .handler(save_id)
        .handler(save_wide)
        .handler(metrics)
        .handler(memo)
        .handler(entry)
        .handler(flags)
        .handler(escaped_ids)
        .handler(raw_reply)
        .handler(ledger)
        .handler(positions)
        .handler(wide)
        .handler(size)
        .handler(echo_size)
        .handler(offsets)
        .handler(narrow)
        .handler(batch)
        .handler(counts)
        .handler(echo)
        .handler(round_trip)
        .handler(watch)
        .handler(set_type)
        .handler(ping);
    #[cfg(feature = "ts-serde-json")]
    let router = router.handler(json_echo);
    let module = router.as_rpc(()).into_module();
    let reply: String = module.call("set_type", (7, "book")).await.unwrap();
    assert_eq!(reply, "book:7");
    let result: serde_json::Value = module.call("numbers", [] as [(); 0]).await.unwrap();
    assert_eq!(result, serde_json::json!([3, 7]));
    let backend = TypeScript::new()
        .without_ts_nocheck()
        .with_client_import("../packages/client/dist/index.js");
    #[cfg(feature = "ts-format")]
    let backend = backend.with_format_config(|config| {
        config
            .quote_style(qubit::ts_format::QuoteStyle::AlwaysSingle)
            .line_width(60);
    });
    let path = format!("target/strict-bindings-{}.mts", std::process::id());
    std::fs::create_dir_all("target").unwrap();
    router.as_codegen().write_type(&path, backend).unwrap();
    let (rpc, _handle) = router.as_rpc(()).into_service();
    let app = axum::Router::new()
        .nest_service("/rpc", rpc)
        .nest("/plain", router.as_plain_http(()));
    let shadow = router.nest("lib", Router::new().with_type::<Shadow<u32>>());
    let rejected = shadow.as_codegen().write_type(
        &path,
        TypeScript::new()
            .without_ts_nocheck()
            .with_client_import("../packages/client/dist/index.js"),
    );
    let output = std::fs::read_to_string(&path).unwrap();
    assert!(!output.contains("@ts-nocheck"));
    std::fs::write(
        &path,
        format!(
            "{output}\n\
        type Actual = Awaited<ReturnType<QubitServer['numbers']['query']>>;\n\
        export const result: Actual = {result};\n\
        export const list: number[] = result;\n{}\n{}\n{}",
            include_str!("path-consumer.ts.inc"),
            include_str!("numeric-consumer.ts.inc"),
            if cfg!(feature = "ts-serde-json") {
                include_str!("json-consumer.ts.inc")
            } else {
                ""
            }
        ),
    )
    .unwrap();
    let status = std::process::Command::new("node")
        .args([
            "packages/client/node_modules/typescript/bin/tsc",
            "--strict",
            "--noUnusedLocals",
            "--module",
            "esnext",
            "--moduleResolution",
            "bundler",
            "--target",
            "es2022",
            &path,
        ])
        .status()
        .unwrap();
    assert!(status.success(), "{output}");
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let host = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let consumer = std::path::Path::new(&path).with_extension("mjs");
    let status = std::process::Command::new("node")
        .arg(&consumer)
        .arg(format!("http://{host}"))
        .arg(usize::MAX.to_string())
        .status()
        .unwrap();
    server.abort();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(consumer).unwrap();
    assert!(status.success());
    // One valid batch per HTTP, WebSocket and multi client.
    assert_eq!(BATCH_WRITES.load(Ordering::SeqCst), 3);
    // Each client saves a safe box and two exact bigints, never a rounded box.
    assert_eq!(ID_WRITES.load(Ordering::SeqCst), 12);
    assert_eq!(WIDE_WRITES.load(Ordering::SeqCst), 4);
    assert_eq!(ORDER_WRITES.load(Ordering::SeqCst), 4);
    assert_eq!(READING_WRITES.load(Ordering::SeqCst), 7);
    // One tagged call, plus an exact offset and its replay per JSON-RPC client.
    assert_eq!(
        CHOICE_WRITES.load(Ordering::SeqCst),
        if usize::BITS == 64 { 7 } else { 1 }
    );
    assert_eq!(
        rejected.unwrap_err().kind(),
        std::io::ErrorKind::InvalidInput
    );
}

#[tokio::test]
async fn nested_query_preserves_compound_types() {
    let router = Router::new().nest("catalog", Router::new().handler(lookup));
    let module = router.as_rpc(()).into_module();
    for (input, expected) in [
        (serde_json::Value::Null, serde_json::json!([null, false])),
        (
            serde_json::json!({"item": "book"}),
            serde_json::json!([{ "item": "book" }, true]),
        ),
    ] {
        let value: serde_json::Value = module.call("catalog.lookup", [input]).await.unwrap();
        assert_eq!(value, expected);
    }

    let types = router
        .as_codegen()
        .generate_type(TypeScript::new().without_preamble())
        .unwrap();
    assert!(types.contains("export type Page<T>"), "{types}");
    assert!(
        types.split_whitespace().collect::<Vec<_>>().join(" ").contains(
            "catalog: { lookup: Query<[page: Page<string> | null], [Page<string> | null, boolean]>"
        ),
        "{types}"
    );
}

fn check_page(id: i32) -> qubit::QubitResult<()> {
    match id {
        404 => Err(qubit::QubitError::Public("Page not found".into())),
        503 => Err(std::io::Error::other("private database diagnostic"))?,
        _ => Ok(()),
    }
}

#[qubit::handler(query)]
fn read_page(_ctx: (), id: i32) -> qubit::QubitResult<Page<String>> {
    check_page(id)?;
    Ok(Page {
        item: "book".into(),
    })
}

#[qubit::handler(mutation)]
async fn save_page(_ctx: (), id: i32) -> qubit::QubitResult<bool> {
    check_page(id)?;
    Ok(true)
}

#[qubit::handler(query)]
fn legacy(_ctx: (), found: bool) -> Result<u32, String> {
    found.then_some(42).ok_or_else(|| "missing".into())
}

fn page_router() -> Router<()> {
    Router::new()
        .handler(read_page)
        .handler(save_page)
        .handler(legacy)
}

#[tokio::test]
async fn only_opted_in_errors_leave_the_result_envelope() {
    use serde_json::{Value, json};

    let router = page_router();
    let module = router.as_rpc(()).into_module();
    for (method, arg, mut expected) in [
        ("read_page", json!(1), json!({"result": {"item": "book"}})),
        (
            "read_page",
            json!(404),
            json!({"error": {"code": -32000, "message": "Page not found"}}),
        ),
        ("save_page", json!(1), json!({"result": true})),
        (
            "save_page",
            json!(503),
            json!({"error": {"code": -32603, "message": "Internal error"}}),
        ),
        ("legacy", json!(true), json!({"result": {"Ok": 42}})),
        (
            "legacy",
            json!(false),
            json!({"result": {"Err": "missing"}}),
        ),
    ] {
        let request = json!({"jsonrpc":"2.0", "id":7, "method":method, "params":[arg]});
        let (raw, _) = module
            .raw_json_request(&request.to_string(), 1)
            .await
            .unwrap();
        expected["id"] = json!(7);
        expected["jsonrpc"] = json!("2.0");
        assert_eq!(serde_json::from_str::<Value>(raw.get()).unwrap(), expected);
    }

    let types = router
        .as_codegen()
        .generate_type(TypeScript::new().without_preamble())
        .unwrap();
    for expected in [
        "read_page: Query<[id: number], Page<string>>",
        "export type Page<T>",
        "save_page: Mutation<[id: number], boolean>",
        if cfg!(feature = "ts-format") {
            "legacy: Query<[found: boolean], { Ok: number } | { Err: string }>"
        } else {
            "legacy: Query<[found: boolean], { Ok : number } | { Err : string }>"
        },
    ] {
        assert!(types.contains(expected), "{types}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Node.js 24+ and a built workspace client"]
async fn typescript_client_errors() {
    struct Denied;
    impl qubit::FromRequestExtensions<()> for Denied {
        async fn from_request_extensions(
            _: (),
            _: qubit::Extensions,
        ) -> Result<Self, qubit::RpcError> {
            Err(qubit::RpcError {
                code: qubit::ErrorCode::ServerError(-32001),
                message: "Access denied".into(),
                data: Some(serde_json::json!({
                    "id": 9007199254740993u64,
                    "rows": [{"id": -9007199254740993i64, "count": 7, "label": "i42"}]
                })),
            })
        }
    }
    #[qubit::handler(query)]
    fn restricted(_ctx: Denied) -> bool {
        unreachable!()
    }
    #[qubit::handler(mutation)]
    fn echo_f32(_ctx: (), value: f32) -> f32 {
        value
    }
    #[qubit::handler(query)]
    fn echo_u64(_ctx: (), value: u64) -> u64 {
        value
    }
    #[qubit::handler(subscription)]
    fn integers() -> impl futures::Stream<Item = u64> {
        futures::stream::iter([7, 9007199254740991, 9007199254740992, 9007199254740993])
    }
    #[qubit::handler(query)]
    fn sizes(_ctx: (), size: usize, offset: isize) -> (Vec<usize>, Vec<isize>) {
        (vec![size], vec![offset])
    }
    #[qubit::handler(mutation)]
    fn store_sizes(_ctx: (), values: Vec<usize>) -> String {
        values[0].to_string()
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    struct Override {
        ordinary: u64,
        #[ts(type = "number")]
        id: u64,
    }
    #[qubit::handler(query)]
    fn override_row() -> Override {
        Override { ordinary: 8, id: 7 }
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    struct Payload {
        id: u64,
        size: usize,
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    #[serde(untagged)]
    enum Named {
        Label(String),
        Row(Payload),
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    #[serde(tag = "kind")]
    enum Tagged {
        Row(Payload),
        Local { id: usize },
    }
    #[qubit::handler(query)]
    fn named_rows(_ctx: (), id: u64) -> (Payload, Vec<Named>, Vec<Tagged>) {
        let row = Payload { id, size: 7 };
        (
            row.clone(),
            vec![Named::Label("a".into()), Named::Row(row.clone())],
            vec![Tagged::Local { id: 7 }, Tagged::Row(row)],
        )
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    #[serde(transparent)]
    struct Id(u64);
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    #[serde(transparent)]
    struct Outer(Id);
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    #[serde(untagged)]
    enum Key {
        Id(u64),
        Label(String),
    }
    #[qubit::handler(query)]
    fn aliases(_ctx: (), n: u64) -> (Box<Id>, Outer, Vec<Key>) {
        (
            Box::new(Id(n)),
            Outer(Id(n)),
            vec![Key::Id(n), Key::Label("abc".into())],
        )
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    #[serde(untagged)]
    enum Ambiguous {
        Id(u64),
        Size(usize),
    }
    #[qubit::handler(query)]
    fn ambiguous(_ctx: (), wide: bool) -> Ambiguous {
        if wide {
            Ambiguous::Id(7)
        } else {
            Ambiguous::Size(7)
        }
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    #[serde(untagged)]
    enum Inlined {
        Id(#[ts(inline)] u64),
        Data { size: usize },
    }
    #[qubit::handler(query)]
    fn inlined(_ctx: (), n: Option<u64>) -> Inlined {
        n.map_or(Inlined::Data { size: 7 }, Inlined::Id)
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    #[serde(untagged)]
    enum Overridden {
        Id(#[ts(type = "bigint")] u64),
        Size(usize),
    }
    #[qubit::handler(query)]
    fn overridden(_ctx: (), n: Option<u64>) -> Overridden {
        n.map_or(Overridden::Size(7), Overridden::Id)
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    #[serde(untagged)]
    enum Mirror {
        Size(#[ts(inline)] usize),
        Data { id: u64 },
    }
    #[qubit::handler(query)]
    fn mirror(_ctx: (), n: Option<u64>) -> Mirror {
        n.map_or(Mirror::Size(7), |id| Mirror::Data { id })
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    #[serde(transparent)]
    struct Wrapped(#[ts(inline)] Box<Mirror>);
    #[qubit::handler(query)]
    fn wrapped(_ctx: (), n: Option<u64>) -> Wrapped {
        Wrapped(Box::new(
            n.map_or(Mirror::Size(7), |id| Mirror::Data { id }),
        ))
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    #[serde(untagged)]
    enum MixedSign {
        Signed(#[ts(inline)] i64),
        Size(usize),
        Offset(#[ts(inline)] isize),
        Unsigned(u64),
        Fields {
            signed: i64,
            unsigned: u64,
            offset: isize,
            size: usize,
        },
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    #[serde(transparent)]
    struct Nested(#[ts(inline)] Box<MixedSign>);
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    #[serde(transparent)]
    struct Alias(Nested);
    #[qubit::handler(query)]
    fn mixed_sign(_ctx: (), variant: u8, signed: i64, unsigned: u64) -> Box<Alias> {
        Box::new(Alias(Nested(Box::new(match variant {
            0 => MixedSign::Signed(signed),
            1 => MixedSign::Size(7),
            2 => MixedSign::Offset(-7),
            3 => MixedSign::Unsigned(unsigned),
            _ => MixedSign::Fields {
                signed,
                unsigned,
                offset: -7,
                size: 7,
            },
        }))))
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    #[serde(untagged)]
    enum MirrorOverride {
        Size(#[ts(type = "number")] usize),
        Data { id: u64 },
    }
    #[qubit::handler(query)]
    fn mirror_override(_ctx: (), n: Option<u64>) -> Box<MirrorOverride> {
        Box::new(n.map_or(MirrorOverride::Size(7), |id| MirrorOverride::Data { id }))
    }
    #[allow(clippy::vec_box, clippy::type_complexity, clippy::redundant_allocation)]
    #[qubit::handler(query)]
    fn boxed() -> (Vec<Box<u64>>, Vec<Box<i64>>, Box<Box<u64>>, Id) {
        let n = 9007199254740993;
        (
            vec![Box::new(7), Box::new(n)],
            vec![Box::new(-7), Box::new(-9007199254740993)],
            Box::new(Box::new(n)),
            Id(n),
        )
    }
    #[qubit::handler(query)]
    async fn widths() -> Page<Vec<(usize, u64, u128)>> {
        Page {
            item: vec![(7, 7, 7), (0, u64::MAX, 18446744073709551617)],
        }
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    struct Mixed {
        #[ts(type = "[number, string]")]
        raw: Box<serde_json::value::RawValue>,
        ids: Vec<Option<u64>>,
        labels: Vec<String>,
    }
    #[qubit::handler(query)]
    fn collision() -> Mixed {
        Mixed {
            raw: serde_json::from_str(r#"[7E0,"7E0"]"#).unwrap(),
            ids: vec![None, Some(7)],
            labels: ["i7", "rtrue", "s", ""].map(String::from).into(),
        }
    }
    #[qubit::handler(mutation)]
    fn echo_mixed(_ctx: (), values: (u128, i128, u32, f64)) -> (u128, i128, u32, f64) {
        values
    }
    let router = page_router()
        .handler(restricted)
        .handler(ping)
        .handler(aliases)
        .handler(ambiguous)
        .handler(inlined)
        .handler(overridden)
        .handler(mirror)
        .handler(wrapped)
        .handler(mixed_sign)
        .handler(mirror_override)
        .handler(boxed)
        .handler(collision)
        .handler(widths)
        .handler(sizes)
        .handler(store_sizes)
        .handler(override_row)
        .handler(named_rows)
        .handler(echo_u64)
        .handler(echo_f32)
        .handler(integers)
        .handler(echo_mixed);
    let bindings = router
        .as_codegen()
        .generate_type(TypeScript::new())
        .unwrap();
    assert!(bindings.contains(r#""api.ping": Query<[], boolean>"#));
    assert!(bindings.contains("export type Id = bigint"), "{bindings}");
    assert!(bindings.contains("export type Outer = Id"), "{bindings}");
    assert!(
        bindings.contains("export type Key = bigint | string"),
        "{bindings}"
    );
    assert!(
        bindings.contains("boxed: Query<[], [Array<bigint>, Array<bigint>, bigint, Id]>"),
        "{bindings}"
    );
    assert!(
        bindings.contains("echo_u64: Query<[value: bigint], bigint>"),
        "{bindings}"
    );
    assert!(
        bindings.contains("widths: Query<[], Page<Array<[number, bigint, bigint]>>, true>"),
        "{bindings}"
    );
    let (rpc, _handle) = router.as_rpc(()).into_service();
    let app = axum::Router::new()
        .nest_service("/rpc", rpc)
        .nest("/plain", router.as_plain_http(()));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let host = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let status = std::process::Command::new("node")
        .args(["--test", "--test-timeout=15000", "tests/rpc-errors.mjs"])
        .env("QUBIT_TEST_ORIGIN", format!("http://{host}"))
        .status()
        .unwrap();
    server.abort();
    assert!(status.success());
}
