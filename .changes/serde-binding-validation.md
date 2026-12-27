---
"qubit-macros": major
"qubit": major
---

**Breaking:** `#[qubit::ts]` and `#[qubit::rpc_type]` reject directional Serde renames and one-way skips that cannot share a TypeScript declaration. Use separate request and response types with ordinary renames, or `#[serde(skip)]` to omit a field in both directions. For `#[serde(transparent)]`, use a single-field wrapper.

Qubit rejects duplicate Serde field names within a struct or enum variant after applying renames and casing rules. Give each field a distinct JSON name.

TypeScript generation rejects request structs combining Serde `tag` and `deny_unknown_fields`. Keep the tagged reply and use a separate request struct without `tag`. OpenRPC still supports both directions. Renaming the TypeScript declaration leaves the Serde tag value unchanged.

TypeScript and OpenRPC export reject buffered inputs with integer or boolean map keys or 128-bit integer values that Serde cannot decode. Remove `#[serde(flatten)]`, use an externally tagged enum or encode those keys and values as strings. Direct arguments and response-only types do not need this conversion.
