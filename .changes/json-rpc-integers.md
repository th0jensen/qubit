---
"@qubit-rs/client": patch
---

`http()`, `ws()` and `multi()` now return exact `bigint` values for JSON integer tokens outside JavaScript’s safe range, including nested replies and subscription items. Safe integers, decimals and exponent tokens remain `number` values.
