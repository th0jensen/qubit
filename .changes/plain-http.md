---
"qubit": minor
"@qubit-rs/client": minor
---

Mount `router.as_plain_http(ctx)` and use `plain_http(base)` for GET queries and POST mutations with ordinary JSON. Keep subscriptions on WebSocket. Use the final endpoint URL because the client rejects redirects.

Regenerate bindings and upgrade tagged preview clients and servers together. A preview client can reject an ordinary reply after the mutation ran. Never retry automatically. Ordinary JSON remains compatible with main, but plain HTTP no longer preserves small bigint identity or protects against intermediaries rounding numbers.

All transports now read safe integer digits as number and larger integers as bigint. Pass primitive bigint for exact large integers. The client rejects nonfinite and unsafe integral numbers, boxed numbers and custom toJSON methods. Use RpcOutput<T> for wide leaves or RpcOutput<T, true> when numeric widths are unknown.
