---
"@qubit-rs/svelte": patch
---

Each server-side `load_api` call now uses its own request's `fetch`, even when loads overlap. Call `load_api(event)` inside each load and avoid caching its client across requests. In SvelteKit, import `browser` from `$app/environment` and pass `{ browser }` to `create_qubit_api` to reuse a WebSocket-capable client only in the browser. Omitting `browser` selects request-local HTTP clients.

During SSR, `init_context()` uses configured `http.fetch` or global `fetch`, which may not resolve relative URLs like `/rpc`. In the browser, the first call selects the shared client's fetch: `event.fetch` for `load_api(event)` or the configured or global fetch for `init_context()`. Browser clients now honor `ws` supplied by a getter.
