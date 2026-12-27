---
"qubit": patch
"qubit-macros": patch
---

Regenerate TypeScript bindings to keep 32-bit integers as `number` in concrete Qubit structs and enums alongside pointer-sized integers. Types with unknown field widths retain the conservative `number | bigint` fallback.
