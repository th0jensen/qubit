---
"qubit": minor
---

Keep client imports when removing `@ts-nocheck`, change the client module path and customize dprint options with `ts-format`.

Use `Router::with_type::<T>()` to include extra types across nested routers or `as_codegen().with_type::<T>()` for one export. `write_type` creates parent directories and leaves unchanged files untouched.

Generation now reports conflicting names and paths before overwriting bindings. Use `#[ts(rename = "BookRecord")]` for an invalid or conflicting declaration name. Rename a procedure if it is also a namespace, such as `books` alongside `books.first`. Nest flattened maps whose keys overlap fields with incompatible values.
