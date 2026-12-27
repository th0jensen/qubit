---
"qubit": minor
"@qubit-rs/client": minor
---

Mount `router.as_plain_http(ctx)` and use `plain_http(base)` for GET queries and POST mutations with ordinary JSON. Keep subscriptions on WebSocket. Use the final endpoint URL because the client rejects redirects.

If you used the tagged preview, upgrade client and server together and regenerate bindings. A preview client can reject a reply after the mutation ran. Never retry automatically. The JavaScript client uses native JSON numbers for now and cannot preserve unsafe integers.
