---
"qubit": minor
---

Return `qubit::QubitResult<T>` from a query or mutation to resolve the client call with `T` or reject it with an RPC error. Regenerate bindings and catch the rejected promise instead of inspecting an `Err` value. Keep `Result<T, E>` when both variants are application data.

Use `qubit::QubitError::Public(message)` only for text clients may see verbatim (`-32000`). Use `QubitError::Private(cause)` for internal failures. Errors converted with `?` are private by default: Qubit logs the cause and sends `Internal error` (`-32603`).
