---
"qubit": minor
"@qubit-rs/client": patch
---

`into_service()` accepts omitted zero arguments, rejects explicit `params: null`, and allows only queries over GET. Send mutations by POST or WebSocket. Notifications have no reply. An oversized batch reply does not undo writes or skip later calls. Do not retry it automatically.

Use `ShutdownGuard::new(handle)` to request shutdown on drop. Treat subscription IDs as opaque. Update the client to receive rejected subscription acknowledgements through `on_error`.
