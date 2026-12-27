---
"qubit-macros": minor
"qubit": minor
---

Group documented RPC handlers with `handlers!` and derive their wire schemas with `#[qubit::rpc_type]`. Export native WebSocket subscription contracts and explicitly list undocumented methods in partial OpenRPC documents.

Use separate request and response types when serde field names differ by direction. Qubit's TypeScript attributes now reject directional rename syntax rather than generating an incorrect shared field name.
