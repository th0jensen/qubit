---
"@qubit-rs/client": patch
---

Reuse a nested client namespace or saved procedure across calls without changing which query, mutation or subscription cleanup runs.

Procedure and namespace names can overlap client operations, plugin names and inherited JavaScript properties. For example, `api.catalog.query.query()` calls the `catalog.query` procedure.
