---
"@qubit-rs/client": major
---

**Breaking:** `build_client` rejects plugins named `query`, `mutate`, `subscribe`, `bind`, `call`, `apply` or `then`. TypeScript rejects these keys and JavaScript throws `TypeError` during client construction. Rename the plugin and its call sites, for example from `query` to `cachedQuery`. Use `satisfies Plugins` instead of annotating the object as `Plugins` to retain its specific method names. RPC procedures and namespaces do not need renaming.
