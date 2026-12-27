# Type a JSON-RPC result

Use `RpcOutput<Data>` for a variable or prop that receives a result from `http`, `ws`, or `multi`. JSON-RPC has no integer width tags, so even nested `bigint` fields become `number | bigint`. Ordinary `number` fields stay `number`.

```ts
import type { RpcOutput } from "@qubit-rs/client";
import type { Data } from "./bindings";

const data: RpcOutput<Data> = await api.data.query();
```

If the generated handler flags a pointer-sized result (for example, `Query<[], Data, true>`), use `RpcOutput<Data, true>` to widen numeric fields too. For tagged `plain_http`, use `Data` directly.

# Cancel a query or mutation

Pass `with_signal(signal)` **after the RPC arguments**. It also works as the only argument to a zero-argument procedure. Existing calls without a signal work as before.

```ts
import { build_client, with_signal, ws } from "@qubit-rs/client";
import type { QubitServer } from "./bindings";

const transport = ws("wss://example.com/rpc");
const api = build_client<QubitServer>(transport);

const search = new AbortController();
const results = api.search.query("coffee", with_signal(search.signal));
search.abort(); // e.g. the search box changed
try {
  await results;
} catch (error) {
  if (!search.signal.aborted) throw error;
}

// The same form works for mutations: api.save.mutate(draft, with_signal(signal)).
transport.close(); // when the owner is finished with the whole transport
```

Only the tagged option carries cancellation. An ordinary argument such as `{ signal: "green" }` remains RPC data. No binding regeneration or Rust change is required for bindings that import the client's `Query` and `Mutation` types.

- `http` forwards the signal to `fetch` for GET and POST. A custom fetch must honor `RequestInit.signal`.
- `ws` drops an aborted request from the send queue. If it already sent the request, it rejects the local promise and ignores the late reply. Other requests and subscriptions keep their socket.
- If the socket disconnects unexpectedly, each active subscription receives one `on_error`. Subscribe again to resume. Calls already sent reject because their outcome is unknown. Only unsent calls wait for reconnect; the client never replays a sent mutation.
- A WebSocket RPC error without a usable request ID (for example, `id: null` on admission failure) resets the connection. In-flight calls reject with a connection error whose `cause` is the peer's RPC error. The client cannot tell which call triggered it.
- Stopping a subscription ends it locally. If setup is still queued, it never reaches the peer. If already sent, a later acknowledgement triggers one unsubscribe on the original socket; later setup errors do not call `on_error` after stop.
- `multi` uses HTTP for queries and mutations. Subscription setup, notifications and manual unsubscribe use the same WebSocket. A reconnect does not restore a lost subscription; subscribe again if needed. HTTP calls combine the call signal with the transport's lifetime using `AbortSignal.any`. `transport.close()` aborts pending fetches and permanently closes the socket.

An already-aborted signal prevents dispatch. A default abort rejects with `AbortError`. Cancellation ends the client's wait; once a request has been sent, **the server may still execute it**, including mutation side effects. Cancel a subscription with its returned unsubscribe function. To shut down the whole `ws` or `multi` transport and stop retries, call `close()` on the transport you passed to `build_client`.

If you decorate a `ws()` or `multi()` transport, subscription setup calls your `mutate` override and manual unsubscribe calls your `query` override. Forward the original payload or use object spread when changing its fields (for example, `{ ...payload, params }`). This preserves the local subscription routing metadata, which is never serialized to JSON.

If you wrap the low-level `subscribe` method as well, forward its trailing arguments. They associate each handler with its acknowledgement and deliver disconnect errors.

Custom WebSocket peers must send the setup reply containing the subscription ID **before** sending any items or the close notification. The client buffers notifications from acknowledgement until the handler registers. It discards frames for unknown or retired IDs, including out-of-order items before the first acknowledgement. Before acknowledging a reused ID, the peer must stop the old producer and send or discard its remaining frames: frames sent after that acknowledgement belong to the new stream.
