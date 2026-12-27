---
"qubit": minor
---

For zero-argument calls, omit `params` or send `[]`. Explicit `params: null` returns `-32602` without running the handler. If you use the raw `into_module()` adapter, send `[]` because it bypasses Qubit's decoder.

Native unary notifications and WebSocket unsubscribe notifications run without a reply, including in batches. Native HTTP returns 204 for notification-only requests. Omit `id` for a notification; `id: null` still requests a reply. Native and Worker dispatch accept string IDs and signed or unsigned 64-bit integer IDs. Send larger IDs as strings. Invalid request envelopes and unsupported IDs return `-32600` with a null ID.

Native HTTP and WebSocket batches keep running calls and notifications in order even when the combined reply exceeds 10 MiB. The server returns one `-32011` error with `id: null`. Retrying the batch can repeat writes.

Use `try_as_rpc(ctx)` to handle duplicate or empty method names before startup. Give each procedure a unique wire name, including the generated `<method>_unsub` names for subscriptions.
