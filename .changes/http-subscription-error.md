---
"qubit": patch
---

HTTP JSON-RPC subscription and unsubscribe calls now return `-32601` (Method not found) instead of `-32603` (Internal error). Use WebSocket for subscriptions.
