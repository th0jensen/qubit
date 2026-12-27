---
"@qubit-rs/svelte": patch
---

Each server load now uses its own fetch without changing shared HTTP options. In universal modules, pass `browser` from `$app/environment` instead of hardcoding `true` to avoid sharing a client across server requests.

In the browser, the first call sets the shared client’s fetch. If `load_api(event)` runs first, it uses `event.fetch`. If `init_context()` runs first, it now honors `http.fetch` and falls back to global `fetch`.

During SSR, `init_context()` no longer inherits the load’s `fetch`. Make request-dependent calls in `load` with the client returned by `load_api(event)`. Component context uses `http.fetch` if configured, otherwise global `fetch`, which may not resolve relative URLs like `/rpc`.
