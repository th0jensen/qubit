---
"qubit": minor
"@qubit-rs/client": minor
---

Pass `with_signal(controller.signal)` after query or mutation arguments to cancel a call. Call `transport.close()` to stop pending work and reconnects. Cancellation cannot undo a sent write. The client never replays sent calls. A WebSocket accepts 1,024 outstanding calls including cancelled sends awaiting a late reply. At capacity new calls reject until a reply or disconnect frees space.

Subscriptions use the WebSocket for setup and teardown, including with `multi`. Disconnects and rejected acknowledgements now report `on_error` once. Updated peers distinguish data from close markers with `qubit.item`. Legacy peers still reserve matching `close_stream` objects for termination.
