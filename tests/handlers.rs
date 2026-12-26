#![allow(unused_variables)]

use qubit::*;

macro_rules! test_handler {
    ($handler:ident = $kind:ident<[$($params:tt)*], $ret:tt>) => {
        test_handler!($handler <()> ($handler) = $kind<[$($params)*], $ret>);
    };

    ($handler:ident ($handler_name:ident) = $kind:ident<[$($params:tt)*], $ret:tt>) => {
        test_handler!($handler <()> ($handler_name) = $kind<[$($params)*], $ret>);
    };

    ($handler:ident <$ctx:ty> = $kind:ident<[$($params:tt)*], $ret:tt>) => {
        test_handler!($handler <$ctx> ($handler) = $kind<[$($params)*], $ret>);
    };

    ($handler:ident <$ctx:ty> ($handler_name:ident) = $kind:ident<[$($params:tt)*], $ret:tt>) => {
        let ty = Router::<$ctx>::new()
            .handler($handler)
            .as_codegen()
            .generate_type(TypeScript::new().without_preamble())
            .unwrap();

        let signature = format!(
            "{handler_name}: {kind}<[{params}], {ret}>",
            handler_name = stringify!($handler_name),
            kind = stringify!($kind),
            params = stringify!($($params)*),
            ret = stringify!($ret),
        );
        if cfg!(feature = "ts-format") {
            assert!(ty.contains(&signature), "{ty}");
        } else {
            assert_eq!(ty, format!("export type QubitServer = {{ {signature}, }};\n"));
        }
    };
}

#[test]
fn typescript_formatting_matches_for_files_and_strings() {
    #[derive(ts_rs::TS, serde::Serialize, Clone)]
    struct Item {
        id: i32,
        name: String,
    }

    #[handler(query)]
    fn item() -> Item {
        todo!()
    }

    let codegen = Router::<()>::new().handler(item).as_codegen();
    let backend = || TypeScript::new().without_preamble().with_router_name("Api");
    let output = codegen.generate_type(backend()).unwrap();
    let path = std::env::temp_dir().join(format!("qubit-bindings-{}.ts", std::process::id()));
    codegen.write_type(&path, backend()).unwrap();
    let file = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(file, output);
    let expected = if cfg!(feature = "ts-format") {
        "export type Item = { id: number; name: string };\n\
         export type Api = { item: Query<[], Item> };\n"
    } else {
        "export type Item = { id: number, name: string, };\n\
         export type Api = { item: Query<[], Item>, };\n"
    };
    assert_eq!(output, expected);
}

#[test]
fn empty_handler() {
    #[handler(query)]
    fn handler() {}

    test_handler!(handler = Query<[], null>);
}

#[test]
fn rename_empty_handler() {
    #[handler(query, name = "some_name")]
    fn handler() {}

    test_handler!(handler(some_name) = Query<[], null>);
}

#[test]
fn empty_mutation_handler() {
    #[handler(mutation)]
    fn handler() {}

    test_handler!(handler = Mutation<[], null>);
}

#[test]
fn unit_ctx_parameter() {
    #[handler(query)]
    fn handler(ctx: ()) {}

    test_handler!(handler = Query<[], null>);
}

#[test]
fn user_ctx_parameter() {
    #[derive(Clone)]
    struct Ctx;

    #[handler(query)]
    fn handler(ctx: Ctx) {}

    test_handler!(handler<Ctx> = Query<[], null>);
}

#[test]
fn primitive_parameters() {
    #[handler(query)]
    fn handler(ctx: (), a: i32, b: String, c: Option<bool>) {}

    test_handler!(handler = Query<[a: number, b: string, c: boolean | null], null>);
}

#[test]
fn primitive_return() {
    #[handler(query)]
    fn handler() -> String {
        todo!()
    }

    test_handler!(handler = Query<[], string>);
}

#[test]
fn subscription_return() {
    #[handler(subscription)]
    fn handler() -> impl futures::Stream<Item = u32> {
        futures::stream::iter([])
    }

    test_handler!(handler = Subscription<[], number>);
}

#[test]
fn everything_query() {
    #[derive(Clone)]
    struct Ctx;

    #[handler(query, name = "other_name")]
    async fn handler(ctx: Ctx, param_1: u32, param_2: String) -> bool {
        todo!()
    }

    test_handler!(handler<Ctx>(other_name) = Query<[param_1: number, param_2: string], boolean>);
}

#[test]
fn everything_mutation() {
    #[derive(Clone)]
    struct Ctx;

    #[handler(mutation, name = "other_name")]
    async fn handler(ctx: Ctx, param_1: u32, param_2: String) -> bool {
        todo!()
    }

    test_handler!(handler<Ctx>(other_name) = Mutation<[param_1: number, param_2: string], boolean>);
}

#[test]
fn everything_subscription() {
    #[derive(Clone)]
    struct Ctx;

    #[handler(subscription, name = "other_name")]
    fn handler(ctx: Ctx, param_1: u32, param_2: String) -> impl futures::Stream<Item = bool> {
        futures::stream::iter([])
    }

    test_handler!(handler<Ctx>(other_name) = Subscription<[param_1: number, param_2: string], boolean>);
}

#[test]
fn extra_types_are_sorted_and_shared_with_handlers() {
    #[derive(Clone, ts_rs::TS, serde::Serialize)]
    struct Zebra;
    #[derive(ts_rs::TS, serde::Serialize)]
    struct Middle;
    #[derive(ts_rs::TS, serde::Serialize)]
    struct Alpha(Vec<Middle>, Zebra);

    #[handler(query)]
    fn zebra() -> Zebra {
        Zebra
    }

    let output = Router::<()>::new()
        .handler(zebra)
        .as_codegen()
        .with_type::<Alpha>()
        .with_type::<Alpha>()
        .generate_type(TypeScript::new())
        .unwrap();
    let names: Vec<_> = output
        .lines()
        .filter_map(|line| line.strip_prefix("export type ")?.split_whitespace().next())
        .collect();
    assert_eq!(names, ["Alpha", "Middle", "Zebra", "QubitServer"]);
    assert!(output.contains(r#"import type { Query } from "@qubit-rs/client";"#));
}

#[test]
fn imports_follow_nested_handlers() {
    #[handler(mutation)]
    fn save() {}
    #[handler(subscription)]
    fn changes() -> impl futures::Stream<Item = u32> {
        futures::stream::iter([])
    }

    let router = Router::<()>::new();
    let empty = router
        .as_codegen()
        .generate_type(TypeScript::new())
        .unwrap();
    assert!(!empty.contains("@qubit-rs/client"));

    let nested = router
        .handler(save)
        .nest("events", Router::new().handler(changes))
        .as_codegen()
        .generate_type(TypeScript::new())
        .unwrap();
    assert!(nested.contains(r#"import type { Mutation, Subscription } from "@qubit-rs/client";"#));
}
