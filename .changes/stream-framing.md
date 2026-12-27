---
"qubit": patch
"@qubit-rs/client": patch
---

Update both the client and native or Worker server to receive stream items that look like completion or error markers as ordinary data. Mixed versions retain legacy framing.

Handle `null` in `on_data` when the item type allows it. A serialization failure ends that stream with `on_error` instead of `on_end`. On an unexpected disconnect, active subscriptions receive `on_error`; subscribe again after reconnecting.

Custom peers must acknowledge setup with a string or a nonnegative JavaScript-safe integer before sending items. Stop the previous producer before reusing a subscription ID.

`multi()` sends setup and unsubscribe over the same WebSocket as the stream. Transport decorators should forward the original payload or spread it when changing fields, pass through all `subscribe` arguments and forward both notification callback arguments.
