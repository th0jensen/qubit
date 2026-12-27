---
"@qubit-rs/client": patch
"@qubit-rs/svelte": patch
"qubit": patch
---

`http()`, `ws()` and `multi()` now return exact `bigint` values for JSON integer tokens outside JavaScript’s safe range, including nested replies and subscription items. Safe integers, decimals and exponent tokens remain `number` values.

Regenerate bindings with the updated client. JSON-RPC accepts bigint arguments and exposes wide integer results as `number | bigint`. Results containing pointer-sized integers conservatively widen numeric fields. `plain_http()` keeps its tagged types.
