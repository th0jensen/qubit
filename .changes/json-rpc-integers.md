---
"@qubit-rs/client": patch
"@qubit-rs/svelte": patch
"qubit": patch
---

`http()`, `ws()` and `multi()` now return exact `bigint` values for JSON integer tokens outside JavaScript’s safe range, including nested replies and subscription items. Safe integers, decimals and exponent tokens remain `number` values.

Upgrade the generator and client together and regenerate bindings. Ordinary numbers stay `number` across ESM and CommonJS. JSON-RPC accepts bigint arguments and exposes wide integer results as `number | bigint`. Results containing pointer-sized integers conservatively widen numeric fields. Narrow with `typeof value === "bigint"` before arithmetic. `plain_http()` keeps its tagged types.

Use exact decimal strings for wide integer object keys, for example `items["9007199254740993"]`. Check for missing entries in boolean, enum and generic maps before reading their values.
