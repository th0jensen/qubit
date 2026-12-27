---
"qubit": minor
"qubit-macros": minor
---

Enable `workers` to serve unary JSON-RPC on Cloudflare Workers. Update both
crates together and use `worker_handler!` for Wasm registration. Shared helpers
can accept `qubit::HandlerInput<F>` and forward handler paths through macros.
