---
"qubit": minor
---

Serve WebSocket subscriptions on Workers with `UnaryRpc::connect`. On native
and Worker sockets, failed item serialization now ends the stream with an
internal error instead of reporting success.
