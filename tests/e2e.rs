use qubit::{Router, TypeScript};

#[qubit::ts]
#[derive(Clone, serde::Deserialize, serde::Serialize)]
struct Page<T> {
    item: T,
}

#[qubit::handler(query)]
fn lookup(_ctx: (), page: Option<Page<String>>) -> (Option<Page<String>>, bool) {
    let found = page.is_some();
    (page, found)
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
        types.contains(
            "catalog: { lookup: Query<[page: Page<string> | null], [Page<string> | null, boolean]>"
        ),
        "{types}"
    );
}
