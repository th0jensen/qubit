---
"qubit": minor
"@qubit-rs/client": patch
---

Opt into Worker WebSocket sessions with `into_socket()` to serve queries, mutations and subscriptions using the existing `ws()` client. Unsubscribe and disconnect cancel idle streams.

Update the client to receive `on_error` instead of `on_end` when a Worker cannot serialize a stream item.
