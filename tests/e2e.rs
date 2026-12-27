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
    async fn legacy() -> Result<u32, String> {
        Err("missing".into())
    }

    let router = Router::new().handler(read).handler(legacy);
    let module = router.as_rpc(()).into_module();
    assert_eq!(module.call::<_, u32>("read", [9]).await.unwrap(), 9);
    assert_eq!(
        module.call::<_, Value>("legacy", [0; 0]).await.unwrap(),
        json!({"Err":"missing"})
    );
    for (id, code, message) in [(0, -32000, "missing"), (1, -32603, "Internal error")] {
        let req = json!({"jsonrpc":"2.0","id":2,"method":"read","params":[id]});
        let (reply, _) = module.raw_json_request(&req.to_string(), 1).await.unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(reply.get()).unwrap()["error"],
            json!({"code":code,"message":message})
        );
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
}
