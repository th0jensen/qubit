---
"qubit": patch
"qubit-macros": patch
---

Regenerate TypeScript bindings to keep 32-bit integers as `number` in concrete Qubit structs and enums, including recursive fields behind `Box`, `Arc`, `Rc` and `Cow`. Generated `usize` and `isize` field declarations change from `number` to `bigint`. RPC boundaries still accept `number | bigint`. Types with unknown field widths retain the conservative fallback.
