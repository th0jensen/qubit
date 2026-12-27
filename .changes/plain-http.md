---
"qubit": minor
"@qubit-rs/client": minor
---

Mount a separate plain HTTP endpoint for queries and mutations and call it with `plain_http` using existing client bindings.

With `serde_json/arbitrary_precision`, plain HTTP rejects ambiguous buffered numbers before dispatch. Use `Plain<T>` and `FromPlainHttp` to select the variant explicitly without changing JSON-RPC decoding.
