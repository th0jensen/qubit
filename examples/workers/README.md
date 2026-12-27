# JSON-RPC on Cloudflare Workers

With Node 24+, pnpm and Rust installed, run from the repository root:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.127 --locked
pnpm install --frozen-lockfile
pnpm --filter @qubit-rs/client build
cd examples/workers
sh build.sh
pnpm test
```

The build writes `bindings.ts` from the compiled Worker. Miniflare runs `worker.js`
in local workerd. For an interactive server, run `npx wrangler@4 dev --local`.

Enable `workers` and pass `worker_handler!(crate::routes::get)` to `handler`,
`openrpc_handler` or `handlers!` on both targets. Shared registration helpers
can accept `qubit::HandlerInput<F>`. Native builds look up the function by type;
Wasm needs the function and its generated metadata module, so use an importable
handler path rather than a local variable holding a function. Cache `into_unary()`
once per isolate: registration allocates permanent method names. The example
counter is isolate-local, not durable storage.

`/rpc` accepts GET with one `input` parameter for queries and POST with an
`application/json` body for queries and mutations. Notifications return 204
when there are no replies. Set application request limits and authenticate
before reading the body or accepting an upgrade.

For WebSockets, call `connect` on the same cached registry once per upgrade.
Pass text frames to `message` and free the session on close or error. The
client can run `countdown` to completion or unsubscribe from `watch` while
it's idle. These sessions live only as long as the Worker connection.
