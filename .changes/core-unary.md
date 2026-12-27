---
"qubit": minor
---

Unary calls reject invalid arguments with `-32602` without exposing deserializer diagnostics. Return `QubitResult<T>` to opt into protocol errors. Ordinary `Result` values remain data. RPC registration no longer renders TypeScript.

Direct `QubitHandler::call` callers now handle `Result<Self::Return, ErrorCode>` just like `try_call`. Use `handler.call(ctx, params)?` (or `handler.call(ctx, params)?.await` for async handlers). Custom implementations should return `Ok(value)` on success and `Err(ErrorCode::InvalidParams)` on decode failure. Router users need no changes.

Send `params: []` for zero-argument calls through raw `into_module()`. jsonrpsee passes both omitted `params` and explicit `null` to the handler as `None`.

Use `Router::with_type::<T>()` to export extra types from nested routers and `TypeScript::new().without_ts_nocheck()` to keep imports while enabling TypeScript checks.
