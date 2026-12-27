---
"@qubit-rs/client": minor
---

Keep the transport passed to `build_client` and call `transport.close()` to permanently shut down `ws` or `multi`. Closing rejects pending WebSocket requests, releases subscriptions, and stops reconnects. Closing `multi` also aborts its pending fetches.

Stopping a queued subscription prevents setup. Stopping after dispatch still cleans up remotely if accepted. A WebSocket RPC error without a usable request ID rejects in-flight calls and reconnects without replaying them.

If `on_data` throws during buffered or live delivery, the subscription releases its listener and reports the error once. It unsubscribes on the original socket if the peer has not already ended the stream.
