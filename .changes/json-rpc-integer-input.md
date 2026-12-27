---
"qubit": patch
---

Reject JSON-RPC arguments before a mutation can receive a rounded integer or mistake a buffered number for a map. For integers outside the i64/u64 range, use typed i128/u128 fields or enable serde_json/arbitrary_precision for Value and Number.
