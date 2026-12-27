# Unary JSON-RPC on Cloudflare Workers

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

Enable `workers` and register each annotated function with `worker_handler!` so
Wasm can use its metadata without a native linker registry. Cache `into_unary()`
once per isolate: registration allocates permanent method names. The example
counter is isolate-local, not durable storage.

`/rpc` accepts GET with one `input` parameter for queries and POST with an
`application/json` body for queries and mutations. Notifications return 204
when there are no replies. Set application request limits and authenticate
before reading the body. This example doesn't serve subscriptions.
