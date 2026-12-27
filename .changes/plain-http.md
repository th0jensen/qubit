---
"qubit": minor
"@qubit-rs/client": minor
---

Mount a separate plain HTTP endpoint for queries and mutations and call it with `plain_http` using existing client bindings.

Use `router.as_plain_http(ctx)` with GET for queries and POST for mutations. Remove empty method components such as `books..list` before mounting the router. Use WebSocket for streams.

Deploy server support before switching clients. Preserve `Accept: application/vnd.qubit.tagged+json`, the response `Content-Type` and exact request digits through proxies. The typed client rejects untagged successes even if a mutation already ran. Keep wide Rust integers as `bigint` and distinguish numeric union variants with an explicit tag.

With `serde_json/arbitrary_precision`, plain HTTP rejects ambiguous buffered numbers before dispatch. Use `Plain<T>` and `FromPlainHttp` to select the variant explicitly without changing JSON-RPC decoding.
