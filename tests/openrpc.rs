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

    #[tokio::test]
    async fn tagged_struct_schemas_match_each_wire_direction() {
        #[rpc_type]
        #[derive(Clone, Serialize, serde::Deserialize)]
        #[serde(tag = "type", deny_unknown_fields)]
        struct Tagged {
            value: u64,
        }
        #[rpc_type]
        #[derive(Clone, Default, Serialize, serde::Deserialize)]
        #[serde(
            default,
            tag = "kind",
            rename(serialize = "wire-name", deserialize = "request")
        )]
        struct Permissive {
            value: u64,
            #[serde(skip_serializing)]
            input: bool,
            #[serde(skip_deserializing)]
            output: bool,
        }
        #[handler(query)]
        fn echo(_ctx: (), strict: Tagged, mut loose: Permissive) -> (Tagged, Permissive) {
            loose.output = loose.input;
            (strict, loose)
        }
        let router = handlers!(echo);
        let doc = router.openrpc("Tags", "1").unwrap();
        let method = &doc["methods"][0];
        let input =
            jsonschema::draft7::new(&json!({"components":doc["components"], "type":"array",
            "items":[method["params"][0]["schema"],method["params"][1]["schema"]]}))
            .unwrap();
        let output = jsonschema::draft7::new(
            &json!({"components":doc["components"], "allOf":[method["result"]["schema"]]}),
        )
        .unwrap();
        let rpc = router.as_rpc(()).into_module();
        for (params, valid) in [
            (json!([{"value":1},{"value":2,"input":true}]), true),
            (
                json!([{"value":1},{"value":2,"input":true,"kind":"ignored"}]),
                true,
            ),
            (json!([{"value":1,"type":"Tagged"},{"value":2}]), false),
        ] {
            let request = json!({"jsonrpc":"2.0","id":1,"method":"echo","params":params});
            let (reply, _) = rpc.raw_json_request(&request.to_string(), 1).await.unwrap();
            let reply: Value = serde_json::from_str(reply.get()).unwrap();
            assert_eq!(input.is_valid(&params), valid, "input: {params}");
            if !valid {
                assert_eq!(reply["error"]["code"], -32602);
                continue;
            }
            let result = &reply["result"];
            assert_eq!(
                *result,
                json!([{"type":"Tagged","value":1},{"kind":"wire-name","value":2,"output":true}])
            );
            assert!(
                output.is_valid(result),
                "schema rejected response: {result}"
            );
            for (i, key) in [(0, "type"), (1, "kind")] {
                let mut wrong = result.clone();
                wrong[i].as_object_mut().unwrap().remove(key);
                assert!(!output.is_valid(&wrong));
                wrong[i][key] = json!("wrong");
                assert!(!output.is_valid(&wrong));
            }
            let mut extra = result.clone();
            extra[0]["extra"] = json!(42);
            assert!(!output.is_valid(&extra));
        }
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

    #[tokio::test]
    async fn flattened_response_preserves_inner_map_keys() {
        use std::collections::BTreeMap;

        #[rpc_type]
        #[derive(Clone, Serialize)]
        struct Counts {
            version: u32,
            #[serde(flatten)]
            groups: BTreeMap<String, BTreeMap<bool, u32>>,
        }
        #[handler(query)]
        fn counts() -> Counts {
            Counts {
                version: 1,
                groups: BTreeMap::from([("other".into(), BTreeMap::from([(false, 2), (true, 3)]))]),
            }
        }

        let router = handlers!(counts);
        let doc = router.openrpc("Counts", "1").unwrap();
        let output = jsonschema::draft7::new(&json!({
            "components": doc["components"], "allOf": [doc["methods"][0]["result"]["schema"]]
        }))
        .unwrap();
        let rpc = router.as_rpc(()).into_module();
        let response: Value = rpc.call("counts", [] as [(); 0]).await.unwrap();
        assert_eq!(response, json!({"version":1,"other":{"false":2,"true":3}}));
        assert!(output.is_valid(&response));
        let mut invalid = response;
        invalid["other"]["neither"] = json!(4);
        assert!(!output.is_valid(&invalid), "schema accepted {invalid}");
    }

    #[tokio::test]
    async fn integer_newtype_map_keys_match_dispatch() {
        use std::collections::BTreeMap;
        #[rpc_type]
        #[derive(Clone, Ord, PartialOrd, Eq, PartialEq, serde::Deserialize, Serialize)]
        struct UserId(u64);
        #[rpc_type]
        #[derive(Clone, Ord, PartialOrd, Eq, PartialEq, serde::Deserialize, Serialize)]
        struct Key<T>(T);
        type Names<K> = BTreeMap<K, String>;
        type Maps = (Names<UserId>, Names<Key<Key<i8>>>, Names<Key<String>>);
        #[handler(query)]
        fn echo(
            _ctx: (),
            users: Names<UserId>,
            signed: Names<Key<Key<i8>>>,
            text: Names<Key<String>>,
        ) -> Maps {
            (users, signed, text)
        }
        let router = handlers!(echo);
        let doc = router.openrpc("Keys", "1").unwrap();
        let method = &doc["methods"][0];
        let items: Vec<_> = method["params"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| &p["schema"])
            .collect();
        let input = jsonschema::draft7::new(&json!({
            "type":"array", "components":doc["components"], "items":items
        }))
        .unwrap();
        let output = jsonschema::draft7::new(
            &json!({"components":doc["components"], "allOf":[method["result"]["schema"]]}),
        )
        .unwrap();
        let rpc = router.as_rpc(()).into_module();
        for (index, key, valid) in [
            (0, "1", true),
            (0, "01", false),
            (0, "-1", false),
            (0, "18446744073709551615", true),
            (0, "18446744073709551616", false),
            (1, "-128", true),
            (1, "-129", false),
            (1, "128", false),
            (1, "-01", false),
            (2, "01", true),
            (2, "anything", true),
        ] {
            let mut params = json!([{}, {}, {}]);
            params[index][key] = json!("name");
            let request = json!({"jsonrpc":"2.0","id":1,"method":"echo","params":params});
            let (reply, _) = rpc.raw_json_request(&request.to_string(), 1).await.unwrap();
            let reply: Value = serde_json::from_str(reply.get()).unwrap();
            if valid {
                assert_eq!(reply["result"], params);
            } else {
                assert_eq!(reply["error"]["code"], -32602);
            }
            assert_eq!(input.is_valid(&params), valid, "input: {params}");
            assert_eq!(output.is_valid(&params), valid, "output: {params}");
        }
    }

    #[tokio::test]
    async fn result_map_keys_match_dispatch_through_component_refs() {
        use std::collections::BTreeMap;
        type Flags = Result<BTreeMap<bool, String>, String>;
        #[rpc_type]
        #[derive(Clone, serde::Deserialize, Serialize)]
        struct Envelope {
            nested: Result<Result<String, BTreeMap<i8, String>>, BTreeMap<u8, String>>,
        }
        #[handler(query)]
        fn echo(_ctx: (), direct: Flags, envelope: Envelope) -> (Flags, Envelope) {
            (direct, envelope)
        }
        let router = handlers!(echo);
        let doc = router.openrpc("Result keys", "1").unwrap();
        let rpc = router.as_rpc(()).into_module();
        let method = &doc["methods"][0];
        // A consumer can load the component directly, without the parameter schema.
        let flags_ref = method["params"][0]["schema"]["$ref"].as_str().unwrap();
        let flags =
            jsonschema::draft7::new(doc.pointer(flags_ref.strip_prefix('#').unwrap()).unwrap())
                .unwrap();
        assert!(flags.is_valid(&json!({"Ok":{"true":"a"}})));
        assert!(!flags.is_valid(&json!({"Ok":{"oops":"a"}})));
        let input =
            jsonschema::draft7::new(&json!({"type":"array", "components":doc["components"],
            "items":[method["params"][0]["schema"], method["params"][1]["schema"]]}))
            .unwrap();
        let output = jsonschema::draft7::new(
            &json!({"components":doc["components"], "allOf":[method["result"]["schema"]]}),
        )
        .unwrap();
        for (direct, nested, valid) in [
            (json!({"Ok":{"oops":"a"}}), json!({"Err":{}}), false),
            (
                json!({"Ok":{"false":"a"}}),
                json!({"Err":{"255":"last"}}),
                true,
            ),
            (
                json!({"Err":"reason"}),
                json!({"Ok":{"Err":{"-128":"a"}}}),
                true,
            ),
            (
                json!({"Err":"reason"}),
                json!({"Ok":{"Err":{"-129":"a"}}}),
                false,
            ),
            (
                json!({"Err":"reason"}),
                json!({"Err":{"256":"overflow"}}),
                false,
            ),
            (
                json!({"Err":"reason"}),
                json!({"Err":{"01":"padded"}}),
                false,
            ),
        ] {
            let params = json!([direct, {"nested":nested}]);
            let request = json!({"jsonrpc":"2.0","id":1,"method":"echo","params":params});
            let (reply, _) = rpc.raw_json_request(&request.to_string(), 1).await.unwrap();
            let reply: Value = serde_json::from_str(reply.get()).unwrap();
            if valid {
                assert_eq!(reply["result"], params);
            } else {
                assert_eq!(reply["error"]["code"], -32602);
            }
            assert_eq!(input.is_valid(&params), valid, "input: {params}");
            assert_eq!(output.is_valid(&params), valid, "output: {params}");
        }
    }

    #[tokio::test]
    async fn char_map_keys_match_dispatch() {
        use std::collections::BTreeMap;

        #[handler(query)]
        fn echo(_ctx: (), chars: BTreeMap<char, String>) -> BTreeMap<char, String> {
            chars
        }
        let router = handlers!(echo);
        let doc = router.openrpc("Characters", "1").unwrap();
        let method = &doc["methods"][0];
        let input = jsonschema::draft7::new(&method["params"][0]["schema"]).unwrap();
        let output = jsonschema::draft7::new(&method["result"]["schema"]).unwrap();
        let rpc = router.as_rpc(()).into_module();
        for (key, valid) in [
            ("🦀", true),
            ("é", true),
            ("", false),
            ("ab", false),
            ("e\u{301}", false),
        ] {
            let map = json!({(key):"hi"});
            let request = json!({"jsonrpc":"2.0","method":"echo","params":[map],"id":1});
            let (reply, _) = rpc.raw_json_request(&request.to_string(), 1).await.unwrap();
            let reply: Value = serde_json::from_str(reply.get()).unwrap();
            if valid {
                assert_eq!(reply["result"], map);
            } else {
                assert_eq!(reply["error"]["code"], -32602);
            }
            assert_eq!(input.is_valid(&map), valid, "input: {map}");
            assert_eq!(output.is_valid(&map), valid, "output: {map}");
        }
    }

    #[tokio::test]
    async fn map_key_schemas_match_dispatch() {
        use std::collections::{BTreeMap, HashMap};
        type Counts = BTreeMap<u64, bool>;
        #[rpc_type]
        #[derive(serde::Deserialize, Clone)]
        #[serde(transparent)]
        struct WrappedCounts(Counts);
        #[rpc_type]
        #[derive(serde::Deserialize, Clone)]
        struct Batch {
            #[serde(rename = "byCount")]
            counts: Vec<WrappedCounts>,
            #[serde(flatten)]
            labels: HashMap<String, bool>,
        }
        #[handler(query)]
        #[allow(unused_variables)]
        fn keys(
            _ctx: (),
            flags: HashMap<bool, bool>,
            counts: Counts,
            signed: BTreeMap<i8, bool>,
            text: BTreeMap<String, bool>,
            batch: Batch,
            wide: BTreeMap<i128, bool>,
        ) -> (HashMap<bool, bool>, Counts) {
            assert_eq!(batch.counts.len(), 1);
            assert!(batch.labels["other"]);
            (flags, batch.counts.into_iter().next().unwrap().0)
        }

        let router = handlers!(keys);
        let doc = router.openrpc("Keys", "1").unwrap();
        let rpc = router.as_rpc(()).into_module();
        let method = &doc["methods"][0];
        let schema = json!({"type":"array", "items":method["params"].as_array().unwrap().iter().map(|p| &p["schema"]).collect::<Vec<_>>(), "components":doc["components"]});
        let validator = jsonschema::draft7::new(&schema).unwrap();
        let output = jsonschema::draft7::new(&method["result"]["schema"]).unwrap();
        assert!(!output.is_valid(&json!([{"other": true}, {}])));
        assert!(!output.is_valid(&json!([{}, {"01": true}])));
        for (arg, key, valid) in [
            (0, "true", true),
            (0, "false", true),
            (0, "other", false),
            (1, "0", true),
            (1, "01", false),
            (1, "-1", false),
            (1, "18446744073709551615", true),
            (1, "18446744073709551616", false),
            (1, "1\n", false),
            (1, "١", false),
            (1, "1e2", false),
            (2, "-128", true),
            (2, "-129", false),
            (2, "127", true),
            (2, "128", false),
            (2, "-0", false),
            (2, "+1", false),
            (2, "-01", false),
            (3, "01", true),
            (3, "other", true),
            (3, "", true),
            (4, "42", true),
            (4, "01", false),
            (5, "-0", true),
            (5, "-170141183460469231731687303715884105728", true),
            (5, "170141183460469231731687303715884105728", false),
        ] {
            let mut params = json!([{}, {}, {}, {}, {"byCount":[{}], "other":true}, {}]);
            let map = if arg == 4 {
                &mut params[arg]["byCount"][0]
            } else {
                &mut params[arg]
            };
            map[key] = json!(true);
            let request = json!({"jsonrpc":"2.0", "id":1, "method":"keys", "params":params});
            let (reply, _) = rpc.raw_json_request(&request.to_string(), 1).await.unwrap();
            let reply: Value = serde_json::from_str(reply.get()).unwrap();
            if valid {
                assert_eq!(
                    reply["result"],
                    json!([params[0], params[4]["byCount"][0]]),
                    "{request}: {reply}"
                );
                assert!(output.is_valid(&reply["result"]));
            } else {
                assert_eq!(reply["error"]["code"], -32602, "{request}: {reply}");
            }
            assert_eq!(
                validator.is_valid(&params),
                valid,
                "schema disagrees with dispatch for {params}"
            );
        }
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
