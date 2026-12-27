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
    let dir = std::env::temp_dir().join(format!("qubit-bindings-{}", std::process::id()));
    let path = dir.join("nested/bindings.ts");
    codegen.write_type(&path, backend()).unwrap();
    let file = std::fs::read_to_string(&path).unwrap();
    assert_eq!(file, output);
    // A fixed timestamp catches even a rewrite within the same filesystem clock tick.
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    codegen.write_type(&path, backend()).unwrap();
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        std::time::UNIX_EPOCH
    );
    codegen.write_type(&path, TypeScript::new()).unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        codegen.generate_type(TypeScript::new()).unwrap()
    );
    std::fs::remove_dir_all(dir).unwrap();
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
fn typescript_preamble_options_are_independent() {
    #[handler(query)]
    fn lookup() {}

    let codegen = Router::<()>::new().handler(lookup).as_codegen();
    let default = codegen.generate_type(TypeScript::new()).unwrap();
    assert!(default.starts_with("/* eslint-disable */\n// @ts-nocheck\n"));
    let checked = codegen
        .generate_type(TypeScript::new().without_ts_nocheck())
        .unwrap();
    assert_eq!(checked, default.replace("// @ts-nocheck\n", ""));
    let custom = codegen
        .generate_type(TypeScript::new().with_client_import("./my\"client"))
        .unwrap();
    let module = if cfg!(feature = "ts-format") {
        r#"'./my"client'"#
    } else {
        r#""./my\"client""#
    };
    assert_eq!(custom, default.replace(r#""@qubit-rs/client""#, module));
    let bare = codegen
        .generate_type(
            TypeScript::new()
                .without_preamble()
                .with_client_import("./client")
                .without_ts_nocheck(),
        )
        .unwrap();
    assert!(bare.starts_with("export type QubitServer"));
    assert!(!bare.contains("import"));
}

#[cfg(feature = "ts-format")]
#[test]
fn dprint_options_compose() {
    #[handler(query)]
    fn lookup() {}

    let codegen = Router::<()>::new().handler(lookup).as_codegen();
    let backend = TypeScript::new()
        .with_client_import("./rpc")
        .with_format_config(|config| {
            config.quote_style(ts_format::QuoteStyle::AlwaysSingle);
        });
    let output = codegen
        .generate_type(backend.with_format_config(|config| {
            config.line_width(40);
        }))
        .unwrap();
    assert!(output.contains("from './rpc';"), "{output}");
    assert!(
        output.contains("export type QubitServer = {\n  lookup: Query<[], null>;\n};"),
        "{output}"
    );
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
    fn handler(ctx: (), a: i32, r#type: String, c: Option<bool>) {}

    test_handler!(handler = Query<[a: number, type: string, c: boolean | null], null>);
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
fn nested_routers_carry_extra_types_into_each_export() {
    #[derive(ts_rs::TS)]
    struct Parent;
    #[derive(ts_rs::TS, serde::Serialize)]
    struct Child;
    #[derive(ts_rs::TS, serde::Serialize)]
    struct Library(Vec<Child>);
    #[derive(ts_rs::TS)]
    struct Local;

    let library = Router::new().with_type::<Library>();
    let router = Router::<()>::new()
        .with_type::<Parent>()
        .nest("api", Router::new().nest("library", library))
        .nest("other", Router::new().with_type::<Child>());
    let output = router
        .as_codegen()
        .with_type::<Local>()
        .with_type::<Child>()
        .generate_type(TypeScript::new())
        .unwrap();
    for name in ["Parent", "Library", "Child", "Local"] {
        assert_eq!(
            output.matches(&format!("export type {name} =")).count(),
            1,
            "{output}"
        );
    }
    let next = router
        .as_codegen()
        .generate_type(TypeScript::new())
        .unwrap();
    assert!(next.contains("export type Library =") && !next.contains("Local"));
    assert_eq!(router.as_rpc(()).into_module().method_names().count(), 0);
}

#[tokio::test]
async fn buffered_types_are_rejected_only_on_input() {
    use std::collections::{BTreeMap, HashMap};

    type Id = u64;
    type Ids = BTreeMap<Id, String>;
    #[rpc_type]
    #[derive(Clone, serde::Deserialize, serde::Serialize)]
    #[serde(tag = "kind")]
    enum Command {
        Add { nums: Ids },
    }
    #[rpc_type]
    #[derive(serde::Deserialize, serde::Serialize)]
    struct Payload {
        flags: HashMap<bool, u32>,
    }
    #[rpc_type]
    #[derive(serde::Deserialize, serde::Serialize)]
    #[serde(untagged)]
    enum Choice<T> {
        Rows(Vec<T>),
    }
    #[rpc_type]
    #[derive(serde::Deserialize, serde::Serialize)]
    #[serde(tag = "kind", content = "data")]
    enum Adjacent {
        Add(#[ts(inline)] BTreeMap<i32, String>),
    }
    #[rpc_type]
    #[derive(serde::Deserialize, serde::Serialize, PartialEq, Eq, Ord, PartialOrd)]
    struct Key(u64);
    #[handler(mutation)]
    fn wrapped(_ctx: (), input: Choice<BTreeMap<Key, String>>) {}
    #[handler(mutation)]
    fn internal(_ctx: (), input: Command) {}
    #[handler(mutation)]
    fn untagged(_ctx: (), input: Choice<Payload>) {}
    #[handler(mutation)]
    fn adjacent(_ctx: (), input: Adjacent) {}

    #[rpc_type]
    #[derive(Clone, serde::Deserialize, serde::Serialize)]
    struct Flat {
        #[serde(flatten)]
        nums: Ids,
    }
    #[rpc_type]
    #[derive(serde::Deserialize, serde::Serialize)]
    struct Extra<T> {
        #[serde(flatten)]
        values: T,
    }
    type Amount = u128;
    #[rpc_type]
    #[derive(Clone, serde::Deserialize, serde::Serialize)]
    #[serde(untagged)]
    enum Payment {
        Val {
            #[ts(type = "bigint")]
            n: Amount,
        },
        Label(String),
    }
    #[rpc_type]
    #[derive(serde::Deserialize, serde::Serialize)]
    struct Adjustment {
        #[ts(type = "number")]
        delta: i128,
    }
    #[handler(mutation)]
    fn pay(_ctx: (), input: Payment) -> Payment {
        input
    }
    #[handler(mutation)]
    fn adjust(_ctx: (), input: Choice<Adjustment>) {}
    let rpc = handlers!(pay).as_rpc(()).into_module();
    let result = rpc
        .call::<_, serde_json::Value>("pay", [serde_json::json!({"n": 7})])
        .await;
    assert!(result.is_err(), "{result:?}");
    assert_eq!(rpc.call::<_, String>("pay", ["ok"]).await.unwrap(), "ok");
    #[rpc_type]
    #[derive(Clone, serde::Deserialize, serde::Serialize)]
    #[serde(tag = "kind")]
    enum Entry {
        Add { amount: Amount },
    }
    #[rpc_type]
    #[derive(serde::Deserialize, serde::Serialize)]
    #[serde(transparent)]
    struct Signed(i128);
    #[handler(mutation)]
    fn flat(_ctx: (), input: Option<Box<Flat>>) {}
    #[handler(mutation)]
    fn extra(_ctx: (), input: Extra<HashMap<bool, String>>) {}
    #[handler(mutation)]
    fn amounts(_ctx: (), input: Entry) {}
    #[handler(mutation)]
    fn signed(_ctx: (), input: Choice<Option<Box<Signed>>>) {}
    #[handler(mutation)]
    fn values(_ctx: (), input: Extra<BTreeMap<String, Vec<Amount>>>) {}

    for (router, detail) in [
        (handlers!(internal), "String keys"),
        (handlers!(untagged), "String keys"),
        (handlers!(adjacent), "String keys"),
        (handlers!(wrapped), "String keys"),
        (handlers!(flat), "flatten"),
        (handlers!(extra), "String keys"),
        (handlers!(amounts), "u128"),
        (handlers!(pay), "u128"),
        (handlers!(adjust), "i128"),
        (handlers!(signed), "i128"),
        (handlers!(values), "u128"),
    ] {
        let error = router
            .as_codegen()
            .generate_type(TypeScript::new())
            .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains(detail), "{error}");
        #[cfg(feature = "openrpc")]
        assert_eq!(
            router.openrpc("Test", "1").unwrap_err().to_string(),
            error.to_string()
        );
    }

    #[rpc_type]
    #[derive(serde::Deserialize, serde::Serialize)]
    enum External {
        Add { nums: Ids, amount: i128 },
    }
    #[handler(query)]
    fn supported(
        _ctx: (),
        nums: Ids,
        cmd: External,
        labels: Choice<BTreeMap<String, u64>>,
        amount: Amount,
        signed: Signed,
        adjustment: Adjustment,
    ) -> (Command, Flat, Entry, Payment) {
        (
            Command::Add { nums: nums.clone() },
            Flat { nums },
            Entry::Add { amount },
            Payment::Val { n: amount },
        )
    }
    let router = handlers!(supported);
    let ts = router
        .as_codegen()
        .generate_type(TypeScript::new())
        .unwrap();
    for name in ["Command", "Flat", "Entry", "Payment", "Adjustment"] {
        assert!(ts.contains(&format!("export type {name}")), "{ts}");
    }
    assert!(
        ts.contains("n: bigint") && ts.contains("delta: number"),
        "{ts}"
    );
    #[cfg(feature = "openrpc")]
    router.openrpc("Test", "1").unwrap();
}

#[test]
fn incompatible_flattened_map_leaves_bindings_intact() {
    use std::collections::BTreeMap;

    #[derive(Clone, serde::Serialize, serde::Deserialize, ts_rs::TS)]
    struct Labels {
        name: String,
        #[serde(flatten)]
        vals: BTreeMap<String, u64>,
    }
    #[handler(query)]
    fn labels(_ctx: (), input: Labels) -> Labels {
        input
    }

    let path = std::env::temp_dir().join(format!("qubit-flatten-{}.ts", std::process::id()));
    std::fs::write(&path, "previous bindings").unwrap();
    #[qubit::ts]
    #[derive(serde::Serialize)]
    struct Collision<K> {
        /// The name, not the Rust identifier, overlaps a boolean key.
        #[serde(rename = "true")]
        flag: u32,
        #[serde(rename = "-7")]
        count: u32,
        #[serde(rename = "Red")]
        color: u32,
        #[serde(flatten)]
        labels: BTreeMap<K, String>,
    }
    #[qubit::ts]
    #[derive(serde::Serialize)]
    enum Color {
        Red,
        Blue,
    }
    assert_eq!(
        serde_json::to_value([Color::Red, Color::Blue]).unwrap(),
        serde_json::json!(["Red", "Blue"])
    );
    let row = Collision {
        flag: 1,
        count: 2,
        color: 3,
        labels: BTreeMap::from([(false, "no".to_owned())]),
    };
    assert_eq!(
        serde_json::to_value(row).unwrap(),
        serde_json::json!({"true":1,"-7":2,"Red":3,"false":"no"})
    );
    for (codegen, field) in [
        (
            Router::<()>::new()
                .as_codegen()
                .with_type::<Collision<bool>>(),
            "true",
        ),
        (
            Router::<()>::new()
                .as_codegen()
                .with_type::<Collision<i32>>(),
            "-7",
        ),
        (
            Router::<()>::new()
                .as_codegen()
                .with_type::<Collision<i64>>(),
            "-7",
        ),
        (
            Router::<()>::new()
                .as_codegen()
                .with_type::<Collision<Color>>(),
            "Red",
        ),
    ] {
        let error = codegen.write_type(&path, TypeScript::new()).unwrap_err();
        for detail in ["Collision", field, "number", "string", "flatten"] {
            assert!(error.to_string().contains(detail), "{error}");
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "previous bindings");
    }
    #[qubit::ts]
    #[derive(serde::Serialize)]
    struct Text(String);
    #[qubit::ts]
    #[derive(serde::Serialize)]
    struct Mixed<K, V> {
        #[serde(flatten)]
        counts: BTreeMap<String, u32>,
        #[serde(flatten)]
        labels: BTreeMap<K, V>,
    }
    let row = Mixed {
        counts: BTreeMap::from([("x".to_owned(), 2)]),
        labels: BTreeMap::from([("y".to_owned(), "hi".to_owned())]),
    };
    assert_eq!(
        serde_json::to_value(row).unwrap(),
        serde_json::json!({"x":2,"y":"hi"})
    );
    for codegen in [
        Router::<()>::new()
            .as_codegen()
            .with_type::<Mixed<String, String>>(),
        Router::<()>::new()
            .as_codegen()
            .with_type::<Mixed<Text, Text>>(),
    ] {
        let error = codegen.write_type(&path, TypeScript::new()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        for detail in ["Mixed", "number", "string", "flatten"] {
            assert!(error.to_string().contains(detail), "{error}");
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "previous bindings");
    }
    let result = Router::<()>::new()
        .handler(labels)
        .as_codegen()
        .write_type(&path, TypeScript::new());
    let contents = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(contents, "previous bindings");
    let error = result.unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    for detail in ["Labels", "name", "string", "bigint", "flatten"] {
        assert!(error.to_string().contains(detail), "{error}");
    }

    #[derive(serde::Serialize, ts_rs::TS)]
    struct Nested {
        #[ts(inline)]
        labels: Labels,
    }
    let error = Router::<()>::new()
        .as_codegen()
        .with_type::<Nested>()
        .generate_type(TypeScript::new().without_preamble())
        .unwrap_err();
    assert!(error.to_string().contains("Nested"), "{error}");

    #[derive(serde::Serialize, ts_rs::TS)]
    struct Fields {
        count: u64,
        #[serde(rename = "a,b:c")]
        label: String,
    }
    #[derive(serde::Serialize, ts_rs::TS)]
    struct Reversed {
        #[serde(flatten)]
        vals: BTreeMap<String, u64>,
        #[serde(flatten)]
        fields: Fields,
    }
    let error = Router::<()>::new()
        .as_codegen()
        .with_type::<Reversed>()
        .generate_type(TypeScript::new())
        .unwrap_err();
    assert!(error.to_string().contains("a,b:c"), "{error}");

    #[qubit::ts]
    #[derive(serde::Serialize)]
    struct Generic<T> {
        name: String,
        #[serde(flatten)]
        values: BTreeMap<String, T>,
    }
    let valid = Router::<()>::new()
        .as_codegen()
        .with_type::<Generic<String>>();
    valid.generate_type(TypeScript::new()).unwrap();
    let error = valid
        .with_type::<Generic<u32>>()
        .generate_type(TypeScript::new())
        .unwrap_err();
    assert!(error.to_string().contains("Generic<number>"), "{error}");
}

#[test]
fn unsupported_map_keys_leave_bindings_intact() {
    use std::collections::BTreeMap;
    #[derive(Clone, serde::Serialize, ts_rs::TS, PartialEq, Eq, PartialOrd, Ord)]
    struct Composite {
        id: u64,
    }
    #[handler(query)]
    fn invalid() -> std::collections::BTreeMap<Composite, String> {
        Default::default()
    }

    let path = std::env::temp_dir().join(format!("qubit-map-{}.ts", std::process::id()));
    std::fs::write(&path, "previous bindings").unwrap();
    let result = Router::<()>::new()
        .handler(invalid)
        .as_codegen()
        .write_type(&path, TypeScript::new());
    let contents = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(contents, "previous bindings");
    let error = result.unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("map key `Composite`"), "{error}");

    #[derive(ts_rs::TS, serde::Serialize)]
    struct Index<K>(std::collections::BTreeMap<K, String>);
    let error = Router::<()>::new()
        .as_codegen()
        .with_type::<Index<u64>>()
        .with_type::<Index<Composite>>()
        .generate_type(TypeScript::new())
        .unwrap_err();
    assert!(error.to_string().contains("map key `Composite`"), "{error}");

    #[derive(Clone, serde::Serialize, ts_rs::TS, PartialEq, Eq, PartialOrd, Ord)]
    struct Key<K>(K);
    #[handler(query)]
    fn wrapped() -> BTreeMap<Key<Composite>, String> {
        BTreeMap::from([(Key(Composite { id: 7 }), "label".into())])
    }
    assert!(serde_json::to_string(&wrapped()).is_err());
    #[derive(serde::Serialize, ts_rs::TS)]
    struct WrappedIndex<K>(BTreeMap<Key<K>, String>);
    for codegen in [
        Router::<()>::new().handler(wrapped).as_codegen(),
        Router::<()>::new()
            .as_codegen()
            .with_type::<WrappedIndex<String>>()
            .with_type::<WrappedIndex<Composite>>(),
    ] {
        let error = codegen.generate_type(TypeScript::new()).unwrap_err();
        assert!(
            error.to_string().contains("map key `Key<Composite>`"),
            "{error}"
        );
    }
}

#[test]
fn unescaped_ts_rs_properties_leave_bindings_intact() {
    #[derive(serde::Serialize, ts_rs::TS)]
    struct Raw {
        #[serde(rename = "abc\"xyz")]
        field: String,
    }
    let path = std::env::temp_dir().join(format!("qubit-quote-{}.ts", std::process::id()));
    std::fs::write(&path, "previous bindings").unwrap();
    let result = Router::<()>::new()
        .with_type::<Raw>()
        .as_codegen()
        .write_type(&path, TypeScript::new());
    let contents = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(contents, "previous bindings");
    let error = result.unwrap_err();
    assert!(error.to_string().contains("quote"), "{error}");
}

#[test]
fn procedure_namespace_conflicts_leave_bindings_intact() {
    #[handler(query)]
    fn books() -> bool {
        true
    }
    #[handler(query)]
    fn first() -> u32 {
        42
    }

    let router = Router::<()>::new()
        .handler(books)
        .nest("books", Router::new().handler(first));
    let error = router
        .as_codegen()
        .generate_type(TypeScript::new())
        .unwrap_err();
    assert!(error.to_string().contains("`books`"), "{error}");

    let nested = Router::new().nest("catalog", router);
    let path = std::env::temp_dir().join(format!("qubit-path-{}.ts", std::process::id()));
    std::fs::write(&path, "previous bindings").unwrap();
    let result = nested
        .as_codegen()
        .write_type(&path, TypeScript::new().without_preamble());
    let contents = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(contents, "previous bindings");
    let error = result.unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("`catalog.books`"), "{error}");
}

#[test]
fn invalid_declaration_names_leave_bindings_intact() {
    #[qubit::ts]
    #[derive(serde::Serialize)]
    #[serde(rename = "book-record")]
    struct Book {
        title: String,
    }
    #[derive(ts_rs::TS)]
    #[ts(rename = "Book<T>")]
    struct Literal;
    #[derive(ts_rs::TS)]
    #[ts(rename = "Book=Other")]
    struct Equals;

    let path = std::env::temp_dir().join(format!("qubit-name-{}.ts", std::process::id()));
    std::fs::write(&path, "previous bindings").unwrap();
    for (router, name) in [
        (Router::<()>::new().with_type::<Book>(), "book-record"),
        (Router::new().with_type::<Literal>(), "Book<T>"),
        (Router::new().with_type::<Equals>(), "Book=Other"),
    ] {
        let codegen = router.as_codegen();
        let error = codegen.write_type(&path, TypeScript::new()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert!(
            error.to_string().contains(name) && error.to_string().contains("ts(rename"),
            "{error}"
        );
        let generated = codegen
            .generate_type(TypeScript::new().without_preamble())
            .unwrap_err();
        assert_eq!(generated.to_string(), error.to_string());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "previous bindings");
    }
    std::fs::remove_file(path).unwrap();
    let codegen = Router::<()>::new().as_codegen();
    for name in ["", "1Api", "my api", "class", "string", "keyof", "Api💡"] {
        let error = codegen
            .generate_type(TypeScript::new().with_router_name(name))
            .unwrap_err();
        assert!(error.to_string().contains("with_router_name"), "{error}");
    }
}

#[test]
fn conflicting_types_leave_existing_bindings_intact() {
    mod actual {
        #[derive(Clone, ts_rs::TS, serde::Serialize)]
        pub struct User {
            pub name: String,
        }
    }
    mod other {
        #[derive(ts_rs::TS, serde::Serialize)]
        pub struct User {
            pub age: u32,
        }
    }
    #[handler(query)]
    fn user() -> actual::User {
        actual::User { name: "Ada".into() }
    }

    let router = Router::<()>::new().handler(user);
    let codegen = router.as_codegen().with_type::<other::User>();
    let path = std::env::temp_dir().join(format!("qubit-conflict-{}.ts", std::process::id()));
    std::fs::write(&path, "previous bindings").unwrap();
    let result = codegen.write_type(&path, TypeScript::new());
    let contents = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(contents, "previous bindings");
    let message = result.unwrap_err().to_string();
    assert!(
        message.contains("actual::User") && message.contains("other::User"),
        "{message}"
    );
    let error = router
        .as_codegen()
        .generate_type(TypeScript::new().with_router_name("User"))
        .unwrap_err();
    assert!(error.to_string().contains("User") && error.to_string().contains("router"));
    let nested = router.nest("library", Router::new().with_type::<other::User>());
    let error = nested
        .as_codegen()
        .generate_type(TypeScript::new())
        .unwrap_err();
    assert_eq!(error.to_string(), message);
}

#[test]
fn generic_parameter_cannot_hide_a_named_dependency() {
    #[derive(serde::Serialize, ts_rs::TS)]
    #[ts(rename = "Local")]
    struct Wrapper<T>(T);
    #[derive(serde::Serialize, ts_rs::TS)]
    struct Shadow<Local> {
        item: Local,
        wrapped: Wrapper<u32>,
    }
    #[qubit::ts(rename = "User")]
    #[derive(serde::Serialize)]
    struct Person {
        id: u32,
    }
    #[qubit::ts]
    #[derive(serde::Serialize)]
    struct Page<User> {
        value: User,
        author: Person,
    }
    let path = std::env::temp_dir().join(format!("qubit-shadow-{}.ts", std::process::id()));
    std::fs::write(&path, "previous bindings").unwrap();
    for (router, name, param) in [
        (
            Router::<()>::new().with_type::<Shadow<String>>(),
            "Shadow",
            "Local",
        ),
        (Router::new().with_type::<Page<String>>(), "Page", "User"),
    ] {
        let error = router
            .as_codegen()
            .write_type(&path, TypeScript::new())
            .unwrap_err();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "previous bindings");
        for detail in [name, param, "rename"] {
            assert!(error.to_string().contains(detail), "{error}");
        }
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn casing_matches_serde() {
    macro_rules! check {
        ($case:tt) => {{
            #[allow(non_camel_case_types)]
            #[qubit::ts]
            #[derive(serde::Serialize)]
            #[serde(rename_all = $case)]
            enum Status {
                In_Progress,
                HttpURL2,
                #[serde(rename = "as-is")]
                Explicit,
            }
            #[allow(non_snake_case)]
            #[qubit::ts]
            #[derive(serde::Serialize)]
            #[serde(rename_all = $case)]
            struct Fields {
                userID_code: u32,
                r#type: u32,
            }
            let bindings = Router::<()>::new()
                .with_type::<Status>()
                .with_type::<Fields>()
                .as_codegen()
                .generate_type(TypeScript::new())
                .unwrap();
            let fields = serde_json::to_value(Fields {
                userID_code: 1,
                r#type: 2,
            })
            .unwrap();
            for key in fields.as_object().unwrap().keys() {
                assert!(
                    bindings.contains(&format!("{key}:"))
                        || bindings.contains(&format!("\"{key}\":")),
                    "{}: {key} missing from {bindings}",
                    $case
                );
            }
            for status in [Status::In_Progress, Status::HttpURL2, Status::Explicit] {
                let wire = serde_json::to_string(&status).unwrap();
                assert!(
                    bindings.contains(&wire),
                    "{}: {wire} missing from {bindings}",
                    $case
                );
            }
        }};
    }
    check!("lowercase");
    check!("UPPERCASE");
    check!("PascalCase");
    check!("camelCase");
    check!("snake_case");
    check!("SCREAMING_SNAKE_CASE");
    check!("kebab-case");
    check!("SCREAMING-KEBAB-CASE");
}

#[test]
fn builtins_are_reserved_only_when_used() {
    #[derive(Clone, ts_rs::TS, serde::Serialize)]
    struct Array<T> {
        item: T,
    }
    #[derive(ts_rs::TS)]
    struct Record;
    #[derive(ts_rs::TS)]
    struct Empty {}
    #[derive(ts_rs::TS, serde::Serialize)]
    struct Inline {
        #[ts(inline)]
        values: Vec<u32>,
    }
    #[derive(ts_rs::TS, serde::Serialize)]
    struct UsesCustom {
        /// A mention of Array<number> in documentation isn't a type reference.
        #[ts(rename = "Array<string>")]
        custom: Array<u32>,
        other: Array<String>,
    }

    #[handler(query)]
    fn numbers() -> Vec<u32> {
        vec![3, 7]
    }
    #[handler(query)]
    fn custom() -> Array<u32> {
        Array { item: 1 }
    }

    let router = Router::<()>::new().handler(numbers);
    let error = router
        .as_codegen()
        .generate_type(TypeScript::new().with_router_name("Array"))
        .unwrap_err();
    assert!(error.to_string().contains("router"));
    let nested = router.nest("lib", Router::new().with_type::<Array<u32>>());
    let error = nested
        .as_codegen()
        .generate_type(TypeScript::new())
        .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("Array") && error.to_string().contains("built-in"));

    let valid = Router::<()>::new()
        .handler(custom)
        .with_type::<Vec<Record>>()
        .with_type::<UsesCustom>();
    let output = valid.as_codegen().generate_type(TypeScript::new()).unwrap();
    assert!(output.contains("export type Record ="));
    let inline = valid.as_codegen().with_type::<Inline>();
    assert!(
        inline
            .generate_type(TypeScript::new().without_preamble())
            .unwrap_err()
            .to_string()
            .contains("Array")
    );
    let empty = valid.as_codegen().with_type::<Empty>();
    assert!(
        empty
            .generate_type(TypeScript::new())
            .unwrap_err()
            .to_string()
            .contains("Record")
    );
}

#[test]
fn inline_builtins_cannot_hide_behind_a_named_field() {
    #[derive(ts_rs::TS, serde::Serialize)]
    struct Array<T> {
        item: T,
    }
    #[derive(ts_rs::TS, serde::Serialize)]
    struct Mixed {
        custom: Array<u32>,
        #[ts(inline)]
        list: Vec<u32>,
    }
    #[derive(ts_rs::TS, serde::Serialize)]
    struct Record;
    #[derive(ts_rs::TS, serde::Serialize)]
    struct Empty {}
    #[derive(ts_rs::TS, serde::Serialize)]
    struct MixedRecord {
        custom: Record,
        #[ts(inline)]
        empty: Empty,
    }

    for (name, library) in [
        ("Array", Router::<()>::new().with_type::<Mixed>()),
        ("Record", Router::new().with_type::<MixedRecord>()),
    ] {
        let codegen = Router::new().nest("lib", library).as_codegen();
        let error = codegen.generate_type(TypeScript::new()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        let message = error.to_string();
        assert!(
            message.contains(name) && message.contains("built-in"),
            "{message}"
        );
    }
}

#[test]
fn only_emitted_imports_reserve_names() {
    #[derive(ts_rs::TS, serde::Serialize)]
    #[ts(rename = "Query")]
    struct Page<T>(T);
    #[handler(query)]
    fn count() -> u32 {
        0
    }

    let router = Router::<()>::new();
    router
        .as_codegen()
        .with_type::<Page<u32>>()
        .generate_type(TypeScript::new())
        .unwrap();
    let error = router
        .handler(count)
        .as_codegen()
        .with_type::<Page<u32>>()
        .generate_type(TypeScript::new())
        .unwrap_err();
    assert!(error.to_string().contains("Query") && error.to_string().contains("import"));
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
