---
"qubit-macros": patch
---

Handlers can be synchronous or asynchronous. The macro preserves the function as written.
Synchronous queries and mutations run inline. On native Tokio servers, move blocking work
to `tokio::task::spawn_blocking` and await it from an async handler.
