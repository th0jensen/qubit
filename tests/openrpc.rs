use futures::stream;
use qubit::{Router, handler, handlers, rpc_type};
use serde::Serialize;

#[rpc_type]
#[derive(Clone, Serialize)]
struct Event {
    #[serde(rename = "eventCount")]
    count: u32,
}

// Actual callbacks, not annotations, determine subscription wire behavior.
#[handler(query, name = "updates")]
fn updates() -> impl futures::Stream<Item = Event> {
    stream::iter([Event { count: 42 }])
}

#[handler(subscription)]
fn ready() -> bool {
    true
}

fn router() -> Router<()> {
    Router::new().nest("events", handlers!(ready, updates))
}

#[cfg(feature = "openrpc")]
#[test]
fn invalid_method_names_fail_before_export() {
    #[handler(query, name = "")]
    fn unnamed() {}
    #[handler(query, name = "events.ready")]
    fn dotted() {}
    #[handler(query, name = "updates_unsub")]
    fn taken() {}

    for (router, cause) in [
        (handlers!(ready, ready), "duplicate RPC method `ready`"),
        (
            router().nest("events", handlers!(ready)),
            "duplicate RPC method `events.ready`",
        ),
        (
            router().handler(dotted),
            "duplicate RPC method `events.ready`",
        ),
        (
            handlers!(taken, updates),
            "duplicate RPC method `updates_unsub`",
        ),
        (handlers!(unnamed), "empty RPC method name"),
    ] {
        for error in [
            router.openrpc("Test", "1").unwrap_err(),
            router.openrpc_partial("Test", "1").unwrap_err(),
        ] {
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
            assert!(error.to_string().contains(cause), "{error}");
        }
    }
}

#[test]
fn group_registration_preserves_rpc_names() {
    let router = router().nest("other", handlers!(ready));
    let rpc = router.as_rpc(()).into_module();
    let mut names: Vec<_> = rpc.method_names().collect();
    names.sort();
    assert_eq!(
        names,
        [
            "events.ready",
            "events.updates",
            "events.updates_unsub",
            "other.ready"
        ]
    );
    #[cfg(feature = "openrpc")]
    assert_eq!(
        router.openrpc("Test", "1").unwrap()["methods"]
            .as_array()
            .unwrap()
            .iter()
            .map(|method| method["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        names
    );
}

#[cfg(feature = "openrpc")]
mod export {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn standalone_schemas_have_no_qubit_annotations() {
        use std::collections::BTreeMap;

        #[rpc_type]
        #[derive(Serialize)]
        struct Key(u16);

        #[rpc_type]
        #[derive(Serialize)]
        #[serde(tag = "kind")]
        #[schemars(title = "Report")]
        struct Tagged {
            values: BTreeMap<Key, bool>,
            flags: Result<BTreeMap<bool, String>, String>,
        }

        let schema = schemars::schema_for!(Tagged).to_value();
        assert_eq!(schema["title"], "Report");
        assert!(!schema.to_string().contains("x-qubit-"));
    }

    #[tokio::test]
    async fn integer_value_bounds_match_dispatch() {
        #[rpc_type]
        #[derive(Clone, Serialize, serde::Deserialize)]
        struct Row {
            signed: Option<i32>,
            positive: std::num::NonZeroU32,
            wide: u64,
        }
        #[handler(query)]
        fn echo(_ctx: (), count: u32, row: Row) -> (u32, Row) {
            (count, row)
        }
        let router = handlers!(echo);
        let doc = router.openrpc("Bounds", "1").unwrap();
        let method = &doc["methods"][0];
        let input = jsonschema::draft7::new(&json!({
            "components":doc["components"], "type":"array",
            "items":[method["params"][0]["schema"],method["params"][1]["schema"]]
        }))
        .unwrap();
        let output = jsonschema::draft7::new(&json!({
            "components":doc["components"], "allOf":[method["result"]["schema"]]
        }))
        .unwrap();
        let native = router.as_rpc(()).into_module();
        #[cfg(feature = "workers")]
        let worker = router.as_rpc(()).into_unary();
        for (count, signed, positive, valid) in [
            (4294967295_i64, Some(-2147483648_i64), 1, true),
            (0, Some(2147483647), 1, true),
            (0, None, 2, true),
            (4294967296, None, 1, false),
            (-1, None, 1, false),
            (0, Some(-2147483649), 1, false),
            (0, Some(2147483648), 1, false),
            (0, None, 0, false),
        ] {
            let params = json!([count,{"signed":signed,"positive":positive,"wide":u64::MAX}]);
            let request =
                json!({"jsonrpc":"2.0","id":1,"method":"echo","params":params}).to_string();
            let (reply, _) = native.raw_json_request(&request, 1).await.unwrap();
            let reply: Value = serde_json::from_str(reply.get()).unwrap();
            #[cfg(feature = "workers")]
            assert_eq!(
                serde_json::from_str::<Value>(&worker.call(&request).await).unwrap(),
                reply
            );
            if valid {
                assert_eq!(reply["result"], params);
            } else {
                assert_eq!(reply["error"]["code"], -32602);
            }
            assert_eq!(input.is_valid(&params), valid, "input: {params}");
            assert_eq!(output.is_valid(&params), valid, "output: {params}");
        }
        for component in ["InputRow", "OutputRow"] {
            let limit = &doc["components"]["schemas"][component]["properties"]["wide"]["maximum"];
            assert_eq!(limit.to_string(), "18446744073709551615");
        }
    }

    #[test]
    fn wide_bounds_are_exact_or_absent() {
        #[handler(query)]
        fn wide() -> (i128, u128) {
            (i128::MIN, u128::MAX)
        }
        let router: Router<()> = handlers!(wide);
        let doc = router.openrpc("Bounds", "1").unwrap();
        let items = &doc["methods"][0]["result"]["schema"]["items"];
        for (schema, keyword, endpoint) in [
            (&items[0], "minimum", i128::MIN.to_string()),
            (&items[0], "maximum", i128::MAX.to_string()),
            (&items[1], "maximum", u128::MAX.to_string()),
        ] {
            let expected = serde_json::to_value(u128::MAX).is_ok().then_some(endpoint);
            assert_eq!(schema.get(keyword).map(Value::to_string), expected);
        }
        assert_eq!(items[1]["minimum"], 0);
    }

    #[test]
    fn mixed_router_reports_all_missing_methods() {
        let router = router().nest("legacy", Router::new().handler(updates).handler(ready));
        let partial = router.openrpc_partial("Example", "1").unwrap();
        let missing = json!(["legacy.ready", "legacy.updates", "legacy.updates_unsub"]);
        assert_eq!(partial["x-qubit-missing-methods"], missing);
        assert!(
            router
                .openrpc("Example", "1")
                .unwrap_err()
                .to_string()
                .contains(&missing.to_string())
        );
        assert_eq!(partial["methods"].as_array().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn describes_the_actual_subscription_messages() {
        use tokio_util::compat::TokioAsyncReadCompatExt;
        let router = router();
        let doc = router.openrpc("Events", "1").unwrap();
        let (rpc, _handle) = router.as_rpc(()).into_service();
        let app = axum::Router::new().fallback_service(rpc);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(axum::serve(listener, app).into_future());
        let socket = tokio::net::TcpStream::connect(addr).await.unwrap().compat();
        let mut client = soketto::handshake::Client::new(socket, "localhost", "/");
        client.handshake().await.unwrap();
        let (mut tx, mut rx) = client.into_builder().finish();
        let mut recv = async || {
            let mut data = Vec::new();
            tokio::time::timeout(
                std::time::Duration::from_secs(5),
                rx.receive_data(&mut data),
            )
            .await
            .unwrap()
            .unwrap();
            serde_json::from_slice::<Value>(&data).unwrap()
        };
        let methods = doc["methods"].as_array().unwrap();
        assert_eq!(methods[0]["result"]["schema"]["type"], "boolean");
        let subscribe = &methods[1];
        let ext = &subscribe["x-qubit-subscription"];
        assert_eq!(subscribe["result"]["schema"]["type"], "string");
        let variants = &ext["paramsSchema"]["properties"]["result"]["anyOf"];
        let event = doc
            .pointer(
                variants[0]["$ref"]
                    .as_str()
                    .unwrap()
                    .strip_prefix('#')
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(event["required"], json!(["eventCount"]));
        assert_eq!(variants[1]["required"], json!(["close_stream", "count"]));
        let framing = &ext["framing"];
        assert_eq!(framing["requestFields"], json!({"x-qubit-stream":2}));
        assert_eq!(framing["item"]["notification"], "qubit.item");
        assert_eq!(framing["close"]["notification"], ext["notification"]);
        for (index, kind) in ["item", "close"].into_iter().enumerate() {
            let props = &framing[kind]["paramsSchema"]["properties"];
            assert_eq!(props["subscription"], subscribe["result"]["schema"]);
            assert_eq!(props["result"], variants[index]);
        }
        for separate in [false, true] {
            let mut request =
                json!({"jsonrpc":"2.0","method":subscribe["name"],"params":[],"id":1});
            if separate {
                request
                    .as_object_mut()
                    .unwrap()
                    .extend(framing["requestFields"].as_object().unwrap().clone());
            }
            tx.send_text(request.to_string()).await.unwrap();
            tx.flush().await.unwrap();
            let ack = recv().await;
            let id = ack["result"].as_str().unwrap();
            for (kind, result) in [
                ("item", json!({"eventCount":42})),
                ("close", json!({"close_stream":id,"count":1})),
            ] {
                let msg = recv().await;
                let frame = if separate { &framing[kind] } else { ext };
                assert_eq!(msg["method"], frame["notification"]);
                assert_eq!(msg["params"], json!({"subscription":id,"result":result}));
                let validator = jsonschema::draft7::new(
                    &json!({"components":doc["components"], "allOf":[frame["paramsSchema"]]}),
                )
                .unwrap();
                assert!(validator.is_valid(&msg["params"]));
            }
        }
        server.abort();
        let unsub = &methods[2];
        assert_eq!(unsub["name"], ext["unsubscribe"]);
        assert_eq!(unsub["params"][0]["schema"], subscribe["result"]["schema"]);
        assert_eq!(unsub["result"]["schema"]["type"], "boolean");
    }
}
