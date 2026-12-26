# Unary HTTP on Workers

This example uses the standard Qubit HTTP client and router. `worker_handler!(difference)` supplies the same macro-generated name, kind and parameter names on Workers that Qubit discovers through the linker on native targets. The async Rust function is still directly callable. `into_unary()` builds a reusable dispatch table from jsonrpsee's registered methods; build it once per isolate because registration allocates permanent method names.

From this directory, with Rust, Node.js 22.12 or later, and `wasm-bindgen-cli` matching `Cargo.lock` (0.2.127):

```sh
rustup target add wasm32-unknown-unknown
npx wrangler@4 dev --local
```

Wrangler runs `sh build.sh`, which builds the Worker and writes `bindings.ts` from that Wasm module. Run the script directly if you only want build outputs. No native Rust binding generator or public schema endpoint is required.

Point `http()` from `@qubit-rs/client` at the local `/rpc` endpoint. `api.math.subtract.query(51, 9)` returns `42` via GET; `api.greet.mutate("Ada")` returns `"Hi, Ada!"` via POST. The fetch handler accepts the client's URL-encoded `input` and JSON request body without any client changes.

To reproduce the `worker-runtime` CI job locally, run the following from this directory with the tools above and Node.js 24. The test starts and disposes its own local `workerd`; it does not need a Cloudflare account.

```sh
pnpm install --frozen-lockfile
pnpm --filter @qubit-rs/client build
sh build.sh
cargo run --locked --example bindings | diff -u - bindings.ts
pnpm test
```

## Limits

- Notifications (no `id`) run without a response. A batch executes in order and returns an array containing only call responses and invalid-request errors. A notification or notification-only batch returns HTTP 204 with an empty body. An explicit `"id": null` is a call and receives a reply.
- The HTTP adapter excludes subscription and unsubscription callbacks, even if registered in the same router. Generate bindings for the handlers you intend to expose.
- Context is initialized once per isolate. Handlers still require `Send` futures and `Send + Sync` context. This example does not supply per-request HTTP extensions, credentials or Worker bindings. Do not use the verb or handler kind as an authorization boundary.
- Invalid handler arguments return JSON-RPC error `-32602`. A public adapter still needs authentication and request/response limits appropriate for the application.
- On Workers the macro reserves a module with the function's name for metadata. On native targets `Router::handler(function)`, binding generation and `into_service()` behave as before, without enabling `workers`.
