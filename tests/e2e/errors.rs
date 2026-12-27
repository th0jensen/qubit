use qubit::{Router, TypeScript};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[tokio::test]
async fn unary_decode_errors_are_private_and_do_not_write() {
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
