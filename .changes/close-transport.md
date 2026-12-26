---
"@qubit-rs/client": minor
---

Keep the transport passed to `build_client` and call `transport.close()` to permanently shut down `ws` or `multi`. Closing rejects pending WebSocket requests, releases subscriptions, and stops reconnects. Closing `multi` also aborts its pending fetches.
