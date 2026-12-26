---
"@qubit-rs/client": minor
---

Pass `with_signal(signal)` after a query or mutation's arguments to cancel that call without closing the transport. Cancellation does not roll back work already sent to the server.
