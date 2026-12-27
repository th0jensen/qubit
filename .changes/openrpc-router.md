---
"qubit-macros": minor
"qubit": minor
---

Group documented RPC handlers with `handlers!` and derive their wire schemas with `#[qubit::rpc_type]`. Export native WebSocket subscription contracts and explicitly list undocumented methods in partial OpenRPC documents.

Enable `openrpc` and use `router.openrpc(title, version)` for a complete document or `openrpc_partial` to list omitted methods. Generic OpenRPC clients need Qubit's subscription extension to consume stream items.
