---
"qubit": minor
---

Serve WebSocket subscriptions on Workers with `UnaryRpc::connect`. Use
`connect_with_limits` to set response bytes, subscriptions and in-flight
messages per socket without changing the defaults for other sockets. On native
and Worker sockets, failed item serialization now ends the stream with an
internal error instead of reporting success.
