# Unary HTTP on Workers

This example uses the standard Qubit HTTP client and router. `worker_handler!(difference)` supplies the same macro-generated name, kind and parameter names on Workers that Qubit discovers through the linker on native targets. The async Rust function is still directly callable. `into_unary()` builds a reusable dispatch table from jsonrpsee's registered methods; build it once per isolate because registration allocates permanent method names.

From this directory, with Rust, Node.js, and `wasm-bindgen-cli` matching `Cargo.lock` (0.2.127):

```sh
rustup target add wasm32-unknown-unknown
cargo run --locked --example bindings > bindings.ts
cargo build --locked --release --lib --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir pkg target/wasm32-unknown-unknown/release/qubit_worker_example.wasm
npx wrangler@4 dev --local
```

Point `http()` from `@qubit-rs/client` at the local `/rpc` endpoint. `api.math.subtract.query(51, 9)` returns `42` via GET; `api.greet.mutate("Ada")` returns `"Hi, Ada!"` via POST. The fetch handler accepts the client's URL-encoded `input` and JSON request body without any client changes.

## Limits

- Only single JSON-RPC requests with IDs are supported. There is no batch, notification, WebSocket, or subscription transport. Subscription and unsubscription callbacks are removed from unary dispatch, even if registered in the same router. Generate bindings for the handlers you intend to expose.
- Context is initialized once per isolate. Handlers still require `Send` futures and `Send + Sync` context. This example does not supply per-request HTTP extensions, credentials or Worker bindings. Do not use the verb or handler kind as an authorization boundary.
- Invalid handler arguments return JSON-RPC error `-32602`. A public adapter still needs authentication and request/response limits appropriate for the application.
- On Workers the macro reserves a module with the function's name for metadata. On native targets `Router::handler(function)`, binding generation and `into_service()` behave as before, without enabling `workers`.
