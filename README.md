<div align="center">
  <img src="./logo.png" alt="" width="120" />
  <h1>Qubit: Seamless RPC For Rust & TypeScript</h1>

  <a href="https://crates.io/crates/qubit"><img src="https://img.shields.io/crates/v/qubit" alt="crates.io" /></a>
  <a href="https://docs.rs/qubit/latest/qubit"><img src="https://img.shields.io/docsrs/qubit" alt="docs.rs" /></a>
  <a href="https://www.npmjs.com/package/@qubit-rs/client"><img src="https://img.shields.io/npm/v/%40qubit-rs%2Fclient" alt="npm" /></a>
  <a href="https://github.com/andogq/qubit/actions/workflows/checks.yml"><img src="https://github.com/andogq/qubit/actions/workflows/checks.yml/badge.svg" alt="checks" /></a>
</div>

Tired of wrestling with RPC boilerplate? Qubit simplifies communication between your Rust services
and TypeScript clients, offering a type-safe and feature-rich development experience, so you can
focus on building amazing applications.

## Features:

- **Generated Type-Safe Clients**: Say goodbye to manual type definitions, Qubit automatically
  generates TypeScript clients based on your Rust API, ensuring a smooth development experience.

- **Subscriptions**: Build real-time, data-driven applications with subscriptions, allowing for
  your Rust server to push data directly to connected TypeScript clients.

- **Build Modular APIs**: Organise your API handlers into nested routers, ensuring simplicity and
  maintainability as your service grows.

- **Serde Compatibility**: Leverage Serde for seamless data serialisation and deserialisation
  between Rust and TypeScript.

- **Built on JSONRPC 2.0**: Need a non-TypeScript client? Use any JSONRPC client in any language
  over WebSockets or HTTP.

- **Proven Base**: Built on established libraries like
  [`ts-rs`](https://github.com/Aleph-Alpha/ts-rs) for type generation and
  [`jsonrpsee`](https://github.com/paritytech/jsonrpsee) as the JSONRPC implementation.

## Getting Started

### Start a Rust server

With stable Rust and Node.js 24 or newer (with npm), create a standalone project. No Qubit checkout is needed.

```sh
cargo new --bin qubit-hello
cd qubit-hello
cargo add 'qubit@=1.0.0-beta.3' axum@0.8
cargo add tokio@1 --features macros,rt-multi-thread,net
```

Replace `src/main.rs` with:

```rs
#[qubit::handler(query)]
async fn hello_world() -> String {
    "Hello, world!".to_string()
}

#[tokio::main]
async fn main() {
    let router = qubit::Router::new().handler(hello_world);
    router
        .as_codegen()
        .write_type("./bindings.ts", qubit::TypeScript::new())
        .unwrap();

    let (service, handle) = router.as_rpc(()).into_service();
    let app = axum::Router::new().nest_service("/rpc", service);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:9944").await.unwrap();
    println!("Listening at http://127.0.0.1:9944/rpc");
    axum::serve(listener, app).await.unwrap();
    handle.stop().unwrap();
}
```

Run the server from `qubit-hello`. It writes `bindings.ts` in the current directory at startup. Leave it running once it prints the listening address.

```sh
cargo run
```

### Call the query from TypeScript

In a second terminal in the same `qubit-hello` directory, install the published client and the TypeScript compiler:

```sh
npm init -y
npm install --save-exact @qubit-rs/client@0.5.0-beta.2
npm install --save-dev typescript@5
```

Save this as `client.mts` beside `bindings.ts`. Node runs `.mts` as an ES module; the type-only import disappears at runtime.

```ts
import { build_client, http } from "@qubit-rs/client";
import type { QubitServer } from "./bindings.ts";

const api = build_client<QubitServer>(http("http://127.0.0.1:9944/rpc"));
const message = await api.hello_world.query();
console.log("received from server:", message);
```

Check the call against the generated types, then run it:

```sh
npx tsc --noEmit --strict --module nodenext client.mts
node client.mts
```

Expected output: `received from server: Hello, world!`. Stop the server with Ctrl+C.

## JSON-RPC GET runs queries only (checkout)

Native HTTP and the Worker example check each GET entry against the router’s registered
queries. A mutation returns `-32601` (method not found) with its request ID. Mutation
notifications do nothing and send no reply. Queries in the same batch still run.

Native GET and the Worker example accept repeated unrelated parameters such as
`?tag=a&tag=b&input=…`. Both accept JSON passed directly to `URLSearchParams` or
encoded first with `encodeURIComponent`, preserving literal values like `100%` and `a%2Fb`.
Send `input` only once. Duplicate `input` parameters return HTTP 400 (`-32700`)
without running either request. For multiple calls, send a JSON-RPC batch in one `input`.

If you sent writes through `GET ?input=…`, send the same JSON-RPC message as the body
of a `POST` with `Content-Type: application/json`, or use a WebSocket for individual calls.
`http()` and `multi()` already use POST for `.mutate()`. Custom Worker adapters must use
`UnaryRpc::call_get` for GET and reserve `UnaryRpc::call` for POST.

## Native batch response limits (checkout)

If a native HTTP or WebSocket batch response exceeds 10 MiB, the server returns one
`-32011` error with `id: null` instead of individual replies. It still dispatches all
entries in order, including later calls and notifications. It does not roll back writes.
Do not retry the whole batch blindly: you could run mutations twice.

## Axum shutdown (checkout)

The [hello-world example](./examples/hello-world/src/main.rs) uses Tokio's `signal` feature
to stop accepting connections on Ctrl+C. Keep `let _shutdown = qubit::ShutdownGuard::new(handle);`
in the same scope as `axum::serve`. When that scope exits or the task is cancelled, the guard
asks Qubit to close open WebSockets. Dropping an individual service clone has no effect.
For tests that need to wait for cleanup, clone `handle` before creating the guard and await
`handle.stopped()` after the guard and all service clones have dropped.

Each native WebSocket accepts up to 64 messages in flight. Set
`router.as_rpc(ctx).with_max_ws_in_flight(8).into_service()` to use eight per socket.
A batch runs sequentially in one slot. An open subscription releases its slot after setup.
At capacity, unsubscribe still runs. Other requests receive `-32009` with their original
IDs, including inside batches. Other notifications are dropped without running or replying.

## Derive TypeScript types (checkout)

Use Qubit’s re-export to derive `TS` without adding `ts-rs` to your `Cargo.toml`:

```rust
#[derive(qubit::ts_rs::TS)]
#[ts(crate = "qubit::ts_rs")]
struct Reading(u8);
```

The `crate` attribute tells the generated code where to find `ts_rs`. The existing
`#[qubit::ts]` shorthand sets this path for you. If you already depend on a
compatible `ts-rs`, `#[derive(ts_rs::TS)]` still works.

## TypeScript bindings (checkout)

Use `Router::new().with_type::<MyType>()` in a library to include a `ts_rs::TS` type and
its dependencies without adding an RPC method. Nested routers carry these exports into the
parent, including when a separate binary or Worker generates the bindings. For a single
export, use `router.as_codegen().with_type::<MyType>()` instead. Repeated registrations
emit one declaration. If distinct types share a TypeScript name, rename one with
`#[ts(rename = "OtherName")]`. Use `TypeScript::new().with_router_name("Api")` to
avoid a conflict with the default `QubitServer` name. Generation also rejects names that
would shadow a built-in the bindings use, such as `Array` for a `Vec<T>` result or
`Record` for an empty object. A custom `Array<T>` field and an inline vector can both
appear as `Array<number>`. Because `ts-rs` deduplicates identical field dependencies,
generation also rejects repeated uses it cannot distinguish from this collision.
Rename the conflicting export before regenerating.

Registering a handler does not generate TypeScript. Rust handlers can receive and
return `#[serde(flatten)]` fields of type `Option<T>`, but binding generation rejects
that shape before writing the file. For a typed client, use a nested optional field
or a separate wire type with optional fields at the top level.

TypeScript also requires distinct names for procedures and namespaces at the same level.
For example, if you register both `books` and `books.first`, generation reports `books`
and leaves existing bindings intact. Rename either the procedure or the namespace.

`router.as_codegen().write_type("generated/api/bindings.ts", qubit::TypeScript::new())`
creates missing directories. It compares the final bytes after formatting and leaves the file
and its modification time unchanged when the output matches.

## JSON-RPC numbers (checkout)

Rust handlers must emit finite `f32` and `f64` values. If a result contains `NaN`
or either infinity, even in a nested field, Qubit returns `-32603` with the message
`Cannot serialize a non-finite number as JSON`. This applies to native and Worker
JSON-RPC and to plain HTTP (HTTP 500, with or without tags). A bad subscription
item stops the stream with `on_error` without delivering that item. Use `Option::None`
or a custom serializer to emit an intentional `null`. Qubit cannot detect a float
that your handler already converted to JSON `null`.

`http()`, `ws()` and `multi()` read ordinary JSON, including nested results and subscription
items. Integer tokens from `-9007199254740991` through `9007199254740991` remain JavaScript
`number` values. Outside that range the client reads the original digits as `bigint`, so
`9007199254740993` becomes `9007199254740993n`. Tokens with a decimal point or exponent
use floating-point `number` semantics, even for `7.0` or `1e30`. Intermediaries must preserve
the integer tokens. The client cannot recover digits rounded upstream.

Upgrade the Rust generator and `@qubit-rs/client` together, then regenerate bindings so
the client can identify pointer-sized results. You can keep your existing `.ts`, `.mts`
or `.cts` extensions, even when bindings and callers use different module formats.
`build_client<QubitServer>(http(url))`
accepts safe numbers or bigint for wide integer arguments and sends ordinary JSON digits.
Use `9007199254740993n` for an exact argument. Unsafe JavaScript numbers go over the wire
in exponent notation so integer parameters reject them instead of accepting rounded digits.
For `i128` and `u128`, send integer digits only. Qubit rejects `7.9` and `-2e4` before
the handler runs, even though `-2e4` represents the integer `-20000`.
The same rules apply to boxed numbers such as `Object(7)`, even inside arrays and objects.
The client rejects `NaN` and infinities before sending the request.

On JSON-RPC and plain HTTP, Qubit rejects a conversion to `f32` or `f64` that would
produce infinity or round an integer token (`-32602` before the handler runs). For
example, a generated `{ index: usize, amount: f64 }` argument can accept `bigint` in
both fields. On a 64-bit server, JSON-RPC accepts `9007199254740993n` for `index` but
rejects it for `amount`. `9007199254740994n` is exactly representable in `f64`.
Qubit sends large `f32` results with enough digits for JavaScript to replay the same
integer. For example, `10000001024` returns as `10000001024`, not `10000001000`.
Decimal and exponent inputs still use floating-point arithmetic: `1e50` fits `f64`
but overflows `f32`. Plain HTTP reserves the `e0` suffix on large integer digits
for its normalized integer check. Custom decoders must validate their own casts.

Serde can buffer a number before choosing a variant or a flattened field. A
positional record or a field alias can match a different variant than the
TypeScript shape suggests. When a buffered integer could round, Qubit tries
decoding the argument again with just that token presented as a float. If Serde
accepts it, Qubit rejects the ambiguous request without calling the handler.
This can reject `16777217` in `f64` or JSON when `f32` is also possible.
Keep custom deserializers free of side effects. Use directly typed fields for
large batches: Qubit rejects arguments requiring more than 16 MiB of replay
work (argument bytes × suspect integer count).

For native and Worker JSON-RPC and both plain HTTP formats, `serde_json::Value` and
`Number` arguments accept integer
tokens from `-9223372036854775808` through `18446744073709551615` by default. Outside
that range, even inside arrays or objects, Qubit returns `-32602` before the handler runs.
Use `i128` or `u128` fields for wider integers, or enable `serde_json/arbitrary_precision`
to preserve their digits in `Value` and `Number`. With that feature, Serde can mistake
buffered numbers for maps in untagged enums and flattened fields. Qubit rejects ambiguous
decimals, exponents, `-0` and out-of-range integers there. Use concrete numeric fields.

In `Value`, maps and buffered objects, Qubit rejects the key `$serde_json::private::RawValue`
and, with arbitrary precision, `$serde_json::private::Number` before the handler runs.
Serde can interpret these objects as scalars. Use a typed `Box<serde_json::value::RawValue>`
field when you need the original JSON text.

For maps keyed by `u64`, `i64`, `u128` or `i128`, use the exact integer string as the
object key, for example `{ "18446744073709551615": "book" }`. For `usize` and `isize`,
numeric lookups still work in the safe range. Outside it, use strings like
`entries["9007199254740993"]` because JavaScript rounds the numeric key before lookup.
Map values follow the same numeric rules as other fields.

Maps can be empty or contain only some keys. Generated bindings mark boolean, enum
and generic map entries optional. Check for a missing entry before using it, for
example `flags.false?.toUpperCase()`.

Serde buffers flattened fields, internally tagged and untagged enums, and
adjacently tagged enums when the content arrives before the tag. In buffered
inputs, Serde passes map keys such as `"true"` and `"7"` as strings. It also
cannot decode `i128` or `u128` values, even `7`.

For `#[qubit::ts]` and `#[qubit::rpc_type]` inputs, TypeScript and OpenRPC
export reject these buffered integer or boolean map keys and 128-bit values,
including aliases. Remove `#[serde(flatten)]` or use an externally tagged enum
to keep the Rust types. Otherwise use `String` keys or decimal strings for
128-bit values. Direct arguments and response-only types keep their types.

JSON-RPC clients expose wide results as `number | bigint`, including nested fields and
subscription items. A `u64` can arrive as `7` or `9007199254740993n`. The generator also
flags results containing `usize` or `isize`, or where numeric metadata is missing.
Repeated `u32` or `f64` fields alone stay `number`. Use `#[qubit::ts]` or
`#[qubit::rpc_type]` to retain numeric widths through inline aliases and nested
containers such as `Option<f32>` and `Vec<Option<usize>>`. With these derives,
`#[ts(type = "number")]` on a field still preserves Rust's `f32` input checks and
`usize` range. A bare ts-rs derive can hide an inline or overridden `usize` beside
a `u32`. The client widens all numeric fields in flagged results. For integer
arithmetic, use `BigInt(value) + 1n` or narrow first with `typeof value === "bigint"`.
Convert bigints to strings before calling `JSON.stringify`.
Pass `plain_http(url)` directly to retain the tagged transport's precise wide integer types.

## Plain HTTP for queries and mutations (checkout)

Mount `axum::Router::new().nest("/plain", router.as_plain_http(ctx))` and use
`build_client<Server>(plain_http("/plain"))` with the same generated bindings. Mount the existing
RPC service separately if you also need JSON-RPC or WebSockets. Plain HTTP has no subscriptions.

For example, `api.catalog.lookup.query("tea")` sends `GET /plain/catalog/lookup?args=%5B%22tea%22%5D`.
The `args` parameter is one URL-encoded JSON array; omit it for zero arguments. Mutations send
`POST /plain/<handler>` with `Content-Type: application/json` and a positional JSON array as the
body, including `[]` for zero arguments. Success returns the handler's JSON value directly.
Invalid arguments return HTTP 400 with a `code` and `message`; the wrong HTTP verb returns 405
with an `Allow` header. Aborting a client call stops waiting for its result and does not roll back
a mutation already sent.

Use `bigint` for `u64`, `i64`, `u128`, and `i128` arguments. The plain client sends their exact
decimal digits and requests `application/vnd.qubit.tagged+json`. **Intermediaries must preserve
request digits** in both the GET `args` parameter and the POST body. For example, parsing and
reserializing a request with JavaScript's `JSON.parse` and `JSON.stringify` changes
`9007199254740993` to `9007199254740992`. The server cannot recover the original value.

In replies, the server tags wide integers as decimal strings (`"i7"`), ordinary strings with
`s`, and raw JSON fragments with `r`.
JSON reserialization preserves these tags, so the client returns `7n` even when an adjacent
`usize` or `u32` returns `7`. Keep `Accept`, `Content-Type` and `Vary: Accept` intact. The
client rejects successful responses without the negotiated media type, including responses
from older servers. A rejected mutation may already have run. Requests without this media
type still receive ordinary JSON. JSON-RPC clients do not negotiate these tags.

Typed plain HTTP excludes untagged unions of `number` and `bigint` arguments. Both `7` and
`7n` encode as `[7]`, so use a discriminator such as `{ kind: "Local", id: number }` versus
`{ kind: "Global", id: bigint }`. The router rejects direct flat numeric unions and unsafe
`usize` or `isize` parameters before dispatch with HTTP 400 (`-32602`). The client sends
unsafe integral JavaScript numbers as floats so nested integer fields reject them too.
Do not rely on the router to detect ambiguous signatures hidden inside custom types.

Use the default `bigint` binding for wide integer fields. Tagged replies reject a direct
record field declared as `number` when Rust serializes a wide integer. Custom overrides
inside enum payloads are unsupported: Serde may erase the active payload type. For
example, an untagged enum with `u64` and `usize` variants serializes
both through the same integer callback. Inline or overridden TypeScript fields can also hide
the source of the integer. Only direct numeric fields can emit bare 64-bit numbers; wrappers
around `usize` or `isize` may therefore fail too. The server rejects `usize` and `isize` values
outside JavaScript's safe integer range. For an untagged 64-bit integer, the server
requires a flat union of `bigint` and nonnumeric primitives. Use tagged variants with explicit
fields when the union also contains objects, aliases or `number`.

### Decimal arguments and enum variants

With `serde_json/arbitrary_precision` enabled anywhere in the dependency graph, Serde can
present a number as a map while deciding which variant to use. A mutation could then store
labels instead of a measurement. Both plain HTTP formats return **400 (`-32602`) before
calling the handler** if a number reaches this untyped buffering step. This applies to
fractions (`1.25` or `7.0`), exponents (`7e0`), `-0`, and integers outside `i64`/`u64`.
It can affect untagged enums, internally tagged payloads and flattened fields, even nested
in a list. It includes large JavaScript numbers restored to exponent form by the typed router.
When Qubit identifies `f64` without a competing `f32`, map, pointer-sized or JSON
destination, it passes decimals and exponents directly as floats. For example, a
tagged pair of `f64` fields accepts both `16777217` and `1e50`.

Directly typed fields such as `f64`, `u128`, `serde_json::Number` and `serde_json::Value`
follow the [numeric argument rules above](#json-rpc-numbers-checkout). Both plain HTTP
formats preserve integer digits in directly typed nested JSON, even when the tagged
router adds `e0` to guard pointer-sized fields. In a buffered variant, Qubit rejects
the request if replaying that marker would round the integer. Neither mode can
recover digits a client already rounded.

To accept these inputs on native plain HTTP, wrap the **handler argument** in `Plain<T>`
and implement `FromPlainHttp` for `T`. Keep the original derives and client types. This
example accepts `[1.25]` as a rate and `[{"source":"sensor"}]` as labels in either mode:

```rust
use qubit::{FromPlainHttp, Plain, Router};
use serde_json::value::RawValue;
use std::collections::BTreeMap;

#[derive(serde::Deserialize, qubit::ts_rs::TS)]
#[ts(crate = "qubit::ts_rs")]
#[serde(untagged)]
enum Metric {
    Labels(BTreeMap<String, String>),
    Rate(f64),
}

impl FromPlainHttp for Metric {
    fn from_plain_http(raw: &RawValue) -> serde_json::Result<Self> {
        if raw.get().starts_with('{') {
            serde_json::from_str(raw.get()).map(Self::Labels)
        } else {
            serde_json::from_str(raw.get()).map(Self::Rate)
        }
    }
}

#[qubit::handler(mutation)]
fn record(_ctx: (), input: Plain<Metric>) -> String {
    match input.0 {
        Metric::Labels(labels) => format!("labels={labels:?}"),
        Metric::Rate(n) => format!("rate={n}"),
    }
}

let app = Router::new().handler(record).as_plain_http(());
```

Enable `serde_json`'s `raw_value` feature to use `RawValue`. The opt-in decoder owns
validation. For variants sharing a shape, read the discriminator and borrow the other
fields as `&RawValue` in a derived struct, then parse each field into its selected Rust
type. Return an error if the choice is ambiguous. Retrying the original untagged enum or
converting the entire object through `Value` can reintroduce wrong variants or hide duplicates.

## Examples

Checkout all the examples in the [`examples`](./examples) directory.

The [Workers example](./examples/workers) serves HTTP calls, notifications and batches plus opt-in WebSocket subscriptions in local `workerd`. Its build writes TypeScript bindings from the same Wasm module it serves.

### OpenRPC export (prototype)

Run `cargo run --locked --features openrpc --example openrpc` to print the
[inventory example](./examples/openrpc.rs) as an OpenRPC 1.3.2 document. To
export your own router, enable `openrpc` and serialize `router.openrpc(title, version)?`.
Register groups with `qubit::handlers!(find, save)`; nest them like any other router.
Use `#[qubit::rpc_type]` instead of `#[qubit::ts]` on custom wire types to derive
TypeScript and JSON Schema without a direct schemars dependency. Keep your serde
derives. Without `openrpc`, the same group and types require only TypeScript support.
External types or custom serializers still need an accurate `JsonSchema` implementation
or a schema override on the containing field. Context types never need a schema.

Integer value schemas include numeric limits that Draft 7 validators can enforce.
For example, `u32` accepts 4294967295 and rejects 4294967296. For 64-bit
limits, use a validator that reads JSON integers without rounding them to doubles.
Enable `serde_json/arbitrary_precision` to export exact 128-bit limits; without
it, the exporter omits endpoints it cannot represent. Export on the server's
target architecture for `usize` and `isize` values or keys.

Boolean map keys accept only `"true"` and `"false"`. Integer keys use decimal
property names within the Rust key type's range: `"1"` is valid for `u64`,
while `"01"`, `"-1"`, and `"18446744073709551616"` are not. String maps
continue to accept all of those names.

A `char` map key must contain one Unicode scalar value: `"🦀"` is valid,
while `""` and `"ab"` are not. TypeScript represents these keys as `string`;
the generated OpenRPC schema and RPC dispatch enforce the length.

With `#[qubit::ts]` or `#[qubit::rpc_type]`, a single-field `#[serde(transparent)]`
struct uses the inner value directly. `Wrapper<T> { inner: T }` generates
`type Wrapper<T> = T`, so pass `7n` for `Wrapper<u64>`, not `{ inner: 7n }`.
On a named `note: Option<String>` field, `#[serde(skip_serializing_if = "Option::is_none")]`
generates `note?: string`. Omit the field for `None`. OpenRPC also accepts `null`
on input, but replies leave the field out. Without the skip attribute, the binding
stays `note: string | null`.

For other predicates, pair `skip_serializing_if` with a field-level `default`
when callers can omit the field. For example, `#[serde(default, skip_serializing_if = "Vec::is_empty")]`
on `items: Vec<u32>` generates `items?: Array<number>`. Read `reply.items?.length ?? 0`.
If requests require `items`, keep it required on the request type and put the
attributes only on the reply type. Likewise, keep a request-only `secret` off
the reply type entirely. Qubit's derives reject `skip_serializing` and
`skip_deserializing`; use `#[serde(skip)]` to omit a field in both directions.

TypeScript has one declaration per Rust type. If a request accepts `inputCount`
and its reply emits `totalCount`, use separate item types with ordinary serde
renames, as the inventory example does. The envelope can stay generic:
`Batch<InputItem>` goes in and `Batch<OutputItem>` comes back. `#[qubit::ts]`
and `#[qubit::rpc_type]` reject directional serde rename syntax. A direct
`ts_rs::TS` derive bypasses Qubit's check; keep its declaration consistent
with the JSON you actually send or receive.

For a struct with `#[serde(tag = "type", deny_unknown_fields)]`, Serde writes
`type` on replies but rejects it on requests. Use a separate request struct
without `tag`. Qubit rejects TypeScript generation before writing bindings if
the tagged struct appears in a request. OpenRPC describes each direction separately.

Use `.handler(...)` for methods without schema metadata, or `.openrpc_handler(...)`
to add one documented method. Strict export lists all missing names and fails.
`openrpc_partial(title, version)?` instead exports the documented methods and lists
every omission in `x-qubit-missing-methods`.

The document describes Qubit's native JSON-RPC service. A WebSocket subscription
returns a numeric ID; its `_unsub` method takes that ID and returns a boolean.
The subscribe method's `x-qubit-subscription.framing` extension describes the
request fields and separate item and close notifications. OpenRPC has no standard
streaming contract; clients ignoring extensions see only the callable methods.
Worker HTTP does not serve subscriptions, and a custom raw jsonrpsee server with
a different ID provider needs its own ID schema.

`ws()` and `multi()` send `"x-qubit-stream": 2` alongside `method` on subscription
setup. Native and Worker WebSockets then send each item as `qubit.item` and use
`<method>_notif` only for completion. Both carry `params: {subscription, result}`.
For items, `result` is the original value. For completion it is `{close_stream, count}`
with the subscription ID and number of delivered items. A serialization failure
adds an `error` with code `-32603` and calls `on_error` instead of `on_end`.
Except for the non-finite number message above, the public message is `Internal error`.
Transport decorators must forward both notification callback arguments.

**Upgrade both ends before streaming objects that look like close markers.**
Older servers ignore the extra field. Older clients omit it. In either case, and
with raw `into_module()`, both kinds of message use `<method>_notif` as described
by the extension's legacy `notification` and `paramsSchema`. Ordinary streams still
work, but a value with `close_stream` equal to the subscription ID is ambiguous.

Run `bash scripts/check-openrpc-client.sh` with Cargo and npm to reproduce CI.
It generates a Rust client with `@open-rpc/generator@2.1.1`, compiles it and
calls `ready` and `inventory.add` on a local Qubit HTTP server. The client sends
`InputBatch` items with `inputCount` and reads `OutputBatch` items with `totalCount`.

The stock crate does not work as generated. The [consumer fixture](./tests/openrpc-client)
compiles the unchanged `src/index.rs` with its own locked manifest because the
generated package lacks a name and `derive_builder`, uses `1.0` as a Cargo version
and leaves `src/lib.rs` empty. Its HTTP adapter replaces the Rust method names
`Ready` and `InventoryAdd` with the document's wire names. The generated client
handles parameters and results without field mapping.

## TypeScript output

Pass the same `TypeScript` options to `write_type()` or `generate_type()`.
By default, Qubit emits `// @ts-nocheck` and imports the handler types it uses
from `@qubit-rs/client`. To let TypeScript check your bindings while keeping
the header and imports, use `without_ts_nocheck()`. Change the module path
only if your client lives elsewhere or you re-export its types.

```rust
let backend = qubit::TypeScript::new()
    .without_ts_nocheck()
    .with_client_import("./rpc-client");
let bindings = router.as_codegen().generate_type(backend)?;
```

`without_preamble()` still omits all comments in the header and all imports,
regardless of builder order. In that case, supply the handler types yourself.

Enable the `ts-format` Cargo feature to format the entire module with dprint's
Deno preset. Override individual options with `with_format_config()`.
Qubit re-exports dprint's configuration types under `qubit::ts_format`, so
you don't need another dependency.

```rust
let backend = qubit::TypeScript::new()
    .without_ts_nocheck()
    .with_format_config(|config| {
        config.quote_style(qubit::ts_format::QuoteStyle::AlwaysSingle)
            .line_width(100);
    });
router.as_codegen().write_type("./bindings.ts", backend)?;
```

## Cargo Features

| Feature            | Description                                                                                                                               |
|--------------------|-------------------------------------------------------------------------------------------------------------------------------------------|
| `workers`          | Enable HTTP dispatch and optional WebSocket sessions for Workers (`wasm32-unknown-unknown`). Native HTTP and WebSocket support stays enabled on native targets. |
| `ts-format`        | Format generated TypeScript types. *Note:* This adds a lot of dependencies.                                                               |
| `ts-serde-json`    | Add TypeScript support for `serde_json`.                                                                                                  |
| `ts-chrono`        | Add TypeScript support for `chrono`.                                                                                                      |
| `ts-bigdecimal`    | Add TypeScript support for `bigdecimal`.                                                                                                  |
| `ts-url`           | Add TypeScript support for `url`.                                                                                                         |
| `ts-uuid`          | Add TypeScript support for `uuid`.                                                                                                        |
| `ts-bson-uuid`     | Add TypeScript support for `bson-uuid`.                                                                                                   |
| `ts-bytes`         | Add TypeScript support for `bytes`.                                                                                                       |
| `ts-indexmap`      | Add TypeScript support for `indexmap`.                                                                                                    |
| `ts-ordered-float` | Add TypeScript support for `ordered-float`.                                                                                               |
| `ts-heapless`      | Add TypeScript support for `heapless`.                                                                                                    |
| `ts-semver`        | Add TypeScript support for `semver`.                                                                                                      |
| `ts-smol-str`      | Add TypeScript support for `smol_str`.                                                                                                    |
| `ts-tokio`         | Add TypeScript support for `tokio`.                                                                                                       |

## FAQs

### Qubit?

The term "Qubit" refers to the fundamental unit of quantum information. Just as a qubit can exist
in a superposition of states, Qubit bridges the gap between Rust and TypeScript, empowering
developers to create truly exceptional applications.

## Prior Art

- [`rspc`](https://github.com/oscartbeaumont/rspc): Similar concept, however uses a bespoke
solution for generating TypeScript types from Rust structs, which isn't completely compatible with
all of Serde's features for serialising and deserialising structs.

- [`trpc`](https://github.com/trpc/trpc): Needs no introduction, however it being restricted to
TypeScript backends makes it relatively useless for Rust developers.
