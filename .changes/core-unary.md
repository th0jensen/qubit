---
"qubit": minor
---

Unary calls reject invalid arguments with `-32602` without exposing deserializer diagnostics. Return `QubitResult<T>` to opt into protocol errors. Ordinary `Result` values remain data. RPC registration no longer renders TypeScript.

Send `params: []` for zero-argument unary calls. Both `into_service()` and `into_module()` reject omitted `params` and explicit `null` because jsonrpsee passes both to the handler as `None`. Supporting omission while rejecting `null` requires distinguishing them in the HTTP layer before jsonrpsee decodes the request.

Use `Router::with_type::<T>()` to export extra types from nested routers and `TypeScript::new().without_ts_nocheck()` to keep imports while enabling TypeScript checks.
