use qubit::{Router, TypeScript};
use std::sync::atomic::{AtomicUsize, Ordering};

#[tokio::test]
#[ignore = "requires Node and a built packages/client"]
async fn native_client_lifecycle() {
    static WRITES: AtomicUsize = AtomicUsize::new(0);

    #[qubit::handler(subscription)]
    fn events(_ctx: (), n: u32) -> impl futures::Stream<Item = Option<u32>> {
        futures::stream::iter([None, Some(n)])
    }
    #[qubit::handler(query)]
    fn empty() {}

    #[qubit::handler(query, name = "item.lookup")]
    fn lookup(_ctx: (), name: String) -> String {
        name
    }
    #[qubit::handler(mutation)]
    async fn subtract(_ctx: (), a: i32, b: i32) -> i32 {
        a - b
    }
    #[qubit::handler(query)]
    fn echo(_ctx: (), n: i128) -> i128 {
        n
    }
    #[qubit::handler(query)]
    fn scores() -> (
        Vec<u32>,
        (f64, u64),
        std::collections::BTreeMap<String, u32>,
    ) {
        (vec![], (0.5, 7), Default::default())
    }
    #[qubit::handler(mutation)]
    fn save(_ctx: (), n: u128, size: usize, ratio: f64) -> (u128, usize, f64) {
        WRITES.fetch_add(1, Ordering::SeqCst);
        (n, size, ratio)
    }
    #[qubit::ts]
    #[derive(Clone, serde::Serialize)]
    struct Sample {
        id: u64,
        pair: (usize, String),
        count: u32,
        offsets: Option<Vec<isize>>,
        next: Option<Box<Self>>,
        limit: Box<usize>,
        delta: std::borrow::Cow<'static, isize>,
    }
    #[qubit::rpc_type]
    #[derive(Clone, serde::Serialize, serde::Deserialize)]
    enum Measurement {
        Named {
            value: i32,
            #[ts(inline)]
            offset: isize,
        },
        Pair(u32, usize),
    }
    #[qubit::handler(query)]
    fn measure(_ctx: (), input: Measurement) -> Measurement {
        input
    }
    #[derive(Clone, serde::Serialize, ts_rs::TS)]
    struct External {
        #[ts(inline)]
        size: usize,
    }
    #[qubit::handler(query)]
    fn external() -> External {
        External { size: 1 }
    }
    #[qubit::handler(subscription)]
    fn samples(_ctx: (), n: u64) -> impl futures::Stream<Item = Vec<Sample>> {
        futures::stream::iter([vec![Sample {
            id: n,
            pair: (7, n.to_string()),
            count: 1,
            offsets: Some(vec![-7]),
            next: None,
            limit: Box::new(5),
            delta: std::borrow::Cow::Owned(-1),
        }]])
    }
    let router = Router::new()
        .handler(echo)
        .handler(scores)
        .handler(save)
        .handler(measure)
        .handler(external)
        .handler(samples)
        .handler(events)
        .handler(empty)
        .nest("catalog", Router::new().handler(lookup).handler(subtract));
    let bindings = router
        .as_codegen()
        .generate_type(TypeScript::new().without_ts_nocheck())
        .unwrap();
    let consumer = r#"
import { build_client, http, with_signal } from '@qubit-rs/client';
const api = build_client<QubitServer>(http('/'));
const item: Promise<string> = api.catalog['item.lookup'].query('book');
// @ts-expect-error The dot belongs to the handler name.
api.catalog.item.lookup.query('book');
type Wide = number | bigint;
const scores: Promise<[number[], [number, Wide], Record<string, number>]> = api.scores.query();
// @ts-expect-error The nested u64 may be a small number.
const alwaysBig: Promise<[number[], [number, bigint], Record<string, number>]> = api.scores.query();
const echo: Promise<Wide> = api.echo.query(7, with_signal(new AbortController().signal));
// @ts-expect-error Small integer replies can be numbers.
const exact: Promise<bigint> = api.echo.query(7n);
// @ts-expect-error Large integer replies can be bigints.
const narrow: Promise<number> = api.echo.query(7n);
const saved: Promise<[Wide, Wide, Wide]> = api.save.mutate(7n, 1n, 0.5);
// @ts-expect-error Direct floats stay number.
api.save.mutate(7, 1, 1n);
api.samples.subscribe(9n, rows => {
  const count: number = rows[0].count;
  const child = rows[0].next;
  if (child) {
    const nestedCount: number = child.count;
    const declared: Pick<Sample, 'limit' | 'delta'> = { limit: 1n, delta: -1n };
    // @ts-expect-error Even in a recursive node, a boxed usize can exceed the safe range.
    const limit: number = child.limit;
    // @ts-expect-error Small borrowed integers still decode to numbers.
    const delta: bigint = child.delta;
  }
  const offsets: Wide[] | null = rows[0].offsets;
  // @ts-expect-error Sizes inside optional vectors can exceed the safe range.
  const offset: number = rows[0].offsets![0];
  const pair: [Wide, string] = rows[0].pair;
  // @ts-expect-error A stream item follows the same safe integer rule.
  const n: bigint = rows[0].id;
  // @ts-expect-error Nested pointer-sized integers can also be large.
  const size: number = rows[0].pair[0];
});
const result = await api.measure.query({ Named: { value: -2, offset: -9007199254740993n } });
api.measure.query({ Pair: [1, 9007199254740993n] });
// @ts-expect-error A u32 input is always a number.
api.measure.query({ Pair: [1n, 2] });
if ('Named' in result) {
  const value: number = result.Named.value;
  // @ts-expect-error An inline isize can exceed the safe range.
  const offset: number = result.Named.offset;
} else {
  const pair: [number, Wide] = result.Pair;
  // @ts-expect-error A usize can exceed the safe range.
  const size: number = result.Pair[1];
}
// @ts-expect-error Direct ts-rs derives can hide a size even with no dependencies.
const externalSize: number = (await api.external.query()).size;
type Tree = bigint | Tree[];
const tree: RpcOutput<Tree> = [[7, 8n]];
const mixed: RpcOutput<[number, bigint]> = [0.5, 7];
const sizes: RpcOutput<number, true> = 1n;
"#;
    let file = "packages/client/dist/consumer.mts";
    std::fs::write(file, bindings + consumer).unwrap();
    let check = std::process::Command::new("packages/client/node_modules/.bin/tsc")
        .args([
            "--strict", "--noEmit", "--target", "ES2022", "--module", "NodeNext", file,
        ])
        .status()
        .unwrap();
    std::fs::remove_file(file).unwrap();
    assert!(check.success());
    let (service, handle) = router.as_rpc(()).into_service();
    let _guard = qubit::ShutdownGuard::new(handle);
    let app = axum::Router::new()
        .nest("/plain", router.as_plain_http(()))
        .fallback_service(service);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(axum::serve(listener, app).into_future());
    let status = tokio::task::spawn_blocking(move || {
        std::process::Command::new("node")
            .arg("packages/client/test/native.mjs")
            .arg(format!("ws://{addr}"))
            .status()
            .unwrap()
    })
    .await
    .unwrap();
    server.abort();
    assert!(status.success());
    assert_eq!(WRITES.load(Ordering::SeqCst), 3);
}
