use qubit::{Router, TypeScript};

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
    assert!(!checked.contains("RpcOutput"));

    #[qubit::handler(query)]
    fn accepts_wide(_ctx: (), n: u64) -> bool {
        n > 0
    }
    let nested = Router::<()>::new()
        .nest("stats", Router::new().handler(accepts_wide))
        .as_codegen()
        .generate_type(TypeScript::new().without_ts_nocheck())
        .unwrap();
    assert!(
        nested
            .lines()
            .any(|line| line.starts_with("import type") && line.contains("RpcOutput"))
    );
}
