---
"qubit": patch
---

Rust results and subscription items containing NaN or infinity now report `-32603` instead of silently returning `null`. Explicit nulls are unchanged.
