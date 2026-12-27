# HTTP and WebSockets on Workers

This example uses the standard Qubit HTTP client and router. `worker_handler!(difference)` supplies the same macro-generated name, kind and parameter names on Workers that Qubit discovers through the linker on native targets. The async Rust function is still directly callable. `into_unary()` builds a reusable dispatch table from jsonrpsee's registered methods; build it once per isolate because registration allocates permanent method names.

From this directory, with Rust, Node.js 22.12 or later, and `wasm-bindgen-cli` matching `Cargo.lock` (0.2.127):

```sh
rustup target add wasm32-unknown-unknown
npx wrangler@4 dev --local
```

Wrangler runs `sh build.sh`, which builds the Worker and writes `bindings.ts` from that Wasm module. Run the script directly if you only want build outputs. No native Rust binding generator or public schema endpoint is required.

Point `http()` from `@qubit-rs/client` at the local `/rpc` endpoint. `api.math.subtract.query(51, 9)` returns `42` via GET; `api.greet.mutate("Ada")` returns `"Hi, Ada!"` via POST. The fetch handler accepts the client's URL-encoded `input` and JSON request body without any client changes.

If you maintain your own fetch adapter, pass GET input to `UnaryRpc::call_get` and POST bodies to `UnaryRpc::call`. Move GET writes to POST with `Content-Type: application/json`. GET returns `-32601` for mutation calls and ignores mutation notifications, including in mixed batches. Queries in those batches still run.

To reproduce the `worker-runtime` CI job locally, run the following from this directory with the tools above and Node.js 24. The test starts and disposes its own local `workerd`; it does not need a Cloudflare account.

```sh
pnpm install --frozen-lockfile
pnpm --filter @qubit-rs/client build
sh build.sh
cargo run --locked --example bindings | diff -u - bindings.ts
pnpm test
```

## WebSocket subscriptions

To opt in, cache `router().as_rpc(()).into_socket()` once per Wasm isolate. On each upgrade, call `connect` with a frame sender, pass text frames to `message`, and drop the session on close or error. See `Session` in `src/lib.rs` and `upgrade()` in `worker.js`. HTTP-only adapters can keep using `into_unary()` alone.

Use `ws()` for the entire subscription, including the initial call and unsubscribe. The socket also accepts unary calls. Each frame carries one JSON-RPC request with an `id`. Use HTTP for batches and notifications. Sessions live only on the current connection and do not resume on reconnect.

The acknowledgement precedes every item and the close marker. Subscription IDs are JavaScript-safe numbers, never reused on the same socket, even across methods. Another socket may use the same number independently. A WebSocket batch is rejected as a whole (`-32600`); an HTTP batch rejects each subscription entry (`-32601`) and still runs its unary calls.

```js
import { build_client, ws } from "@qubit-rs/client";

const transport = ws("ws://127.0.0.1:8787/rpc");
const api = build_client(transport);
api.countdown.subscribe(3, { on_data: console.log, on_error: console.error, on_end: transport.close });
```

With the updated client and Worker, `events` delivers two objects that look like close markers as ordinary data. The client requests `"x-qubit-stream": 2` so the Worker sends items as `qubit.item` and closes as `events_notif`. Upgrade both ends for this distinction. Mixed versions use the legacy notification for both.

If an item cannot be serialized, the Worker stops the stream and adds an `error` to the `close_stream` marker. The updated client calls `on_error` once with `error.cause.code` set to `-32603`. Older clients treat the marker as normal completion. The `readings` example demonstrates this failure after one valid item.

The subscription test uses a second socket to check that unsubscribe and disconnect drop idle `watch` streams. The `active` counter is local to the example isolate.

## Limits

- Notifications (no `id`) run without a response. A batch executes in order and returns an array containing only call responses and invalid-request errors. A notification or notification-only batch returns HTTP 204 with an empty body. An explicit `"id": null` is a call and receives a reply.
- The HTTP adapter excludes subscription and unsubscription callbacks, even if registered in the same router. Generate bindings for the handlers you intend to expose.
- Context is initialized once per isolate. Handlers still require `Send` futures and `Send + Sync` context. This example does not supply per-request HTTP extensions, credentials or Worker bindings. Do not use the verb or handler kind as an authorization boundary.
- Invalid handler arguments return JSON-RPC error `-32602`. A public adapter still needs authentication and request/response limits appropriate for the application.
- On Workers the macro reserves a module with the function's name for metadata. On native targets `Router::handler(function)`, binding generation and `into_service()` behave as before, without enabling `workers`.
