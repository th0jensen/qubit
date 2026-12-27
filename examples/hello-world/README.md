# Hello, world!

This example uses the Rust crate and TypeScript client from this checkout. To use the published packages instead, follow [Getting Started](../../README.md#getting-started).

Start in the repository root with stable Rust, Node.js 24 or newer, and the pnpm version in the root `package.json`. Build the workspace client once, then start the server from the example directory so it generates `bindings.ts` next to `index.ts`:

```sh
pnpm install --frozen-lockfile
pnpm --filter @qubit-rs/client build
cd examples/hello-world
cargo run
```

Leave the server running. In another terminal, from the repository root:

```sh
pnpm --filter hello-world check
pnpm --filter hello-world start
```

The client prints `received from server: Hello, world!` after an HTTP query. Stop the server with Ctrl+C.
