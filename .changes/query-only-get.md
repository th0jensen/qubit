---
"qubit": patch
---

Native JSON-RPC GET and the Worker example now run only registered queries. Move GET writes to POST or WebSocket. In custom Worker adapters, use `UnaryRpc::call_get` for GET and `UnaryRpc::call` for POST. GET mutation calls return `-32601` and mutation notifications are ignored, including in batches.

Send `input` only once. Duplicate `input` parameters return HTTP 400 without dispatch. For multiple calls, put one JSON-RPC batch in `input`.
