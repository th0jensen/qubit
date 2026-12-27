---
"qubit": patch
---

Reject JSON-RPC arguments before a mutation can receive a rounded integer or mistake a buffered number for a map. For integers outside the i64/u64 range, use typed i128/u128 fields or enable serde_json/arbitrary_precision for Value and Number.

Reject integer tokens that would round in typed float fields and values that would overflow f32 or f64 before JSON-RPC and plain HTTP handlers run.

Preserve nested JSON integer arguments in both plain HTTP formats or reject them before dispatch. Return large f32 integers with enough digits for JavaScript clients to replay them exactly.

Check buffered enum and flattened field inputs before mutations run. If the numeric destination is ambiguous, Qubit can reject an integer that fits f64 but would round in f32.
