---
"qubit": minor
---

Keep `let _shutdown = qubit::ShutdownGuard::new(handle);` in the scope that runs `axum::serve` to close WebSockets on exit or cancellation. Dropping one service clone does not stop the server. To wait for accepted WebSocket calls, clone the `qubit::ServerHandle` before moving it into the guard and await `stopped()` on the clone after dropping the guard and all service clones.

Set `with_max_connections` and `with_max_ws_in_flight` on `router.as_rpc(ctx)` before `into_service()`. By default, concurrent HTTP requests and open WebSockets share 100 slots. Excess requests receive HTTP 429. Each socket admits 64 messages at once, counting a batch as one. At capacity, unsubscribe still runs, other calls receive `-32009`, and other notifications are dropped. Use a call with an ID when you need to know whether the server accepted it.
