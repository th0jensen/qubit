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

1. Add the required dependencies

```toml
# Cargo.toml
[dependencies]
qubit = "1.0.0-beta.2"

serde = { version = "1.0", features = ["derive"] } # Required for serialisable types
futures = "0.3" # Required for streaming functionality

tokio = { version = "1.44", features = ["full"] }
axum = "0.8"
hyper = { version = "1.6", features = ["server"] }
```

```bash
pnpm i @qubit-rs/client@latest
```

2. Create a Qubit handler

```rs
#[qubit::handler(query)]
async fn hello_world() -> String {
    "Hello, world!".to_string()
}
```

3. Define a qubit router and save the generated TS types
```rs
#[tokio::main]
async fn main() {
    // Define available handlers
    let router = qubit::Router::new().handler(hello_world);

    // Write out TypeScript bindings
    router
        .as_codegen()
        .write_type("./bindings.ts", qubit::TypeScript::new())
        .unwrap();
}
```

4. Attach the Qubit router to an Axum router, and start the server
```rs
// Create a service and handle
let (qubit_service, qubit_handle) = router.as_rpc(()).into_service();

// Nest into an Axum router at /rpc
let axum_router = axum::Router::<()>::new().nest_service("/rpc", qubit_service);

// Start a Hyper server
axum::serve(
    tokio::net::TcpListener::bind(("127.0.0.1", 9944))
        .await
        .unwrap(),
    axum_router,
)
.await
.unwrap();

// Shutdown qubit
qubit_handle.stop().unwrap();
```

5. Make requests from a TypeScript client

```ts
// Import transport from client, and generated server type
import { build_client, http } from "@qubit-rs/client";
import type { QubitServer } from "./bindings.ts";

// Connect with the API
const api = build_client<QubitServer>(http("http://localhost:9944/rpc"));

// Call the handlers
const message = await api.hello_world.query();
console.log("received from server:", message);
```

## Native service in this checkout

`router.as_rpc(ctx).into_service()` returns the service and its handle. Keep
`let _guard = qubit::ShutdownGuard::new(handle);` in the serving scope to stop
new RPC calls and drain accepted WebSocket calls on drop. Axum owns the listener.
Drop all service clones before awaiting `stopped()` on a saved handle clone.

GET accepts queries only, including in batches. Use POST or WebSocket for mutations.
For zero arguments, omit `params` or send `[]`. Explicit `null` is invalid.
Notifications have no reply (HTTP 204). The native service limits requests and
batch replies to 10 MiB. An oversized batch reply does **not** cancel later writes.

## Plain HTTP in this checkout

Mount `axum::Router::new().nest("/plain", router.as_plain_http(ctx))` and use
`build_client<QubitServer>(plain_http("/plain"))` with the same bindings.
Mount RPC separately for subscriptions. For `api.catalog.lookup.query("tea")`,
send `GET /plain/catalog/lookup?args=%5B%22tea%22%5D`. The `args` parameter is one
URL-encoded JSON array. Omit it for zero arguments. Dots in names also map to slashes.

Mutations use POST with `Content-Type: application/json` and a positional JSON array
as the body, including `[]` for zero arguments. Success returns the JSON value directly.
Invalid arguments return 400 with `code` and `message`. Wrong verbs return 405 with `Allow`.
Pass `with_signal(controller.signal)` last to cancel a call. Cancellation cannot undo a write.

## Numbers in this checkout

HTTP, plain HTTP and WebSocket (including Workers) use ordinary JSON digits.
`7n` sends `7` and returns `7`; `9007199254740993n` sends `9007199254740993`
and returns `9007199254740993n`. Integer tokens outside ±9,007,199,254,740,991
become `bigint`. Decimal and exponent tokens stay `number`. Strings and keys stay strings.

Pass plain JSON data plus primitive `bigint`. The client rejects boxed numbers,
`toJSON` methods, nonfinite numbers and unsafe integral numbers (including large floats).
Regenerate bindings. `RpcOutput<T>` widens `bigint` leaves to `number | bigint`;
`RpcOutput<T, true>` also widens numbers where Rust sizes or nested widths are unknown.
Validate sensitive floats in your domain. Neither Serde conversions nor intermediaries
that parse and rewrite JSON can guarantee the original digits survive.

## OpenRPC in this checkout

Run `cargo run --locked --features openrpc --example openrpc` to print the
[inventory API](./examples/openrpc.rs). `bash scripts/check-openrpc-client.sh`
generates a Rust client, compiles it and calls the example over HTTP. The test
transport maps generated Rust method names back to their JSON-RPC names.

Use `#[qubit::rpc_type]` for wire types and `qubit::handlers!` or
`Router::openrpc_handler` to register documented methods. `openrpc` requires
complete coverage. `openrpc_partial` lists methods registered with `.handler()`
in `x-qubit-missing-methods`, including generated unsubscribe methods.

Input and output schemas follow separate Serde directions. For TypeScript, use
separate request and response types when the names differ. Export does not
guarantee decoding: Serde can reject flattened numeric keys or buffered 128-bit
fields. Prefer nested maps or string keys in those requests.

## Examples

Checkout all the examples in the [`examples`](./examples) directory.

The [Cloudflare Workers example](./examples/workers) serves JSON-RPC over HTTP and
WebSockets, including subscriptions, and generates TypeScript bindings from Wasm.

## Cargo Features

| Feature            | Description                                                                                                                               |
|--------------------|-------------------------------------------------------------------------------------------------------------------------------------------|
| `ts-format`        | Format generated TypeScript types. *Note:* This adds a lot of dependencies.                                                               |
| `ts-esm`           | Ensure `import` statements conform with the ES Modules spec by appending `.js` to paths. This likely isn't needed if a bundler is in use. |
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
