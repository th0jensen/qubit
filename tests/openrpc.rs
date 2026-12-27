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

#[test]
fn invalid_method_names_fail_before_export() {
    #[handler(query, name = "")]
    fn unnamed() {}
    #[handler(query, name = "events.ready")]
    fn dotted() {}
    #[handler(query, name = "updates_unsub")]
    fn taken() {}

    let path = std::env::temp_dir().join(format!("qubit-invalid-router-{}.ts", std::process::id()));
    std::fs::write(&path, "keep existing bindings").unwrap();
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
        let codegen = router.as_codegen();
        for error in [
            router.try_as_rpc(()).err().expect("invalid router"),
            codegen.generate_type(qubit::TypeScript::new()).unwrap_err(),
            codegen
                .write_type(&path, qubit::TypeScript::new())
                .unwrap_err(),
            #[cfg(feature = "openrpc")]
            router.openrpc("Test", "1").unwrap_err(),
            #[cfg(feature = "openrpc")]
            router.openrpc_partial("Test", "1").unwrap_err(),
        ] {
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
            assert!(error.to_string().contains(cause), "{error}");
        }
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "keep existing bindings"
        );
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn typescript_follows_callback_shapes() {
    let output = router()
        .as_codegen()
        .generate_type(qubit::TypeScript::new())
        .unwrap();
    assert!(output.contains("ready: Query<[], boolean>"), "{output}");
    assert!(
        output.contains("updates: Subscription<[], Event>"),
        "{output}"
    );
}

#[test]
fn group_registration_preserves_rpc_names() {
    let router = router().nest("other", handlers!(ready));
    let rpc = router.try_as_rpc(()).unwrap().into_module();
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
    let bindings = router
        .as_codegen()
        .generate_type(qubit::TypeScript::new())
        .unwrap();
    assert_eq!(bindings.matches("ready: Query").count(), 2);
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
        let router = router();
        let doc = router.openrpc("Events", "1").unwrap();
        let rpc = router.as_rpc(()).into_module();
        let methods = doc["methods"].as_array().unwrap();
        assert_eq!(methods[0]["result"]["schema"]["type"], "boolean");
        let subscribe = &methods[1];
        let ext = &subscribe["x-qubit-subscription"];
        assert_eq!(subscribe["result"]["schema"]["type"], "integer");
        let request = json!({"jsonrpc":"2.0","method":subscribe["name"],"params":[],"id":1});
        let (reply, mut stream) = rpc.raw_json_request(&request.to_string(), 4).await.unwrap();
        let id = serde_json::from_str::<Value>(reply.get()).unwrap()["result"]
            .as_u64()
            .unwrap();
        assert!(id <= subscribe["result"]["schema"]["maximum"].as_u64().unwrap());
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
        assert_eq!(
            variants[1]["properties"]["error"]["required"],
            json!(["code", "message"])
        );
        for result in [
            json!({"eventCount":42}),
            json!({"close_stream":id,"count":1}),
        ] {
            let msg: Value = serde_json::from_str(stream.recv().await.unwrap().get()).unwrap();
            assert_eq!(msg["method"], ext["notification"]);
            assert_eq!(msg["params"], json!({"subscription":id,"result":result}));
        }
        let unsub = &methods[2];
        assert_eq!(unsub["name"], ext["unsubscribe"]);
        assert_eq!(unsub["params"][0]["schema"], subscribe["result"]["schema"]);
        assert_eq!(unsub["result"]["schema"]["type"], "boolean");
        assert!(
            !rpc.call::<_, bool>(unsub["name"].as_str().unwrap(), [id])
                .await
                .unwrap()
        );
    }
}
