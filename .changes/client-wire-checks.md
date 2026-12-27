---
"@qubit-rs/client": patch
---

Built-in transports reject `NaN` and infinities before dispatch, including in nested arguments. Send `null` explicitly to clear an optional field.

Custom JSON-RPC peers must echo the request ID with the same value and type (`0` and `"0"` differ). A mismatched HTTP reply rejects the call. Malformed or unmatched WebSocket replies reset the connection and reject pending sent calls. Check the error's `cause` for a peer error. Do not automatically retry a sent mutation: it may have run already.
