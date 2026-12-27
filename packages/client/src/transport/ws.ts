import type { Transport } from ".";
import {
  type RpcRequest,
  type RpcResponse,
  type SubscriptionScope,
  encode_request,
  is_subscription_id,
  subscription_rpc,
} from "../jsonrpc";
import { type SocketOptions, create_promise_manager, create_socket, create_subscription_manager } from "../util";

export function ws(host: string, socket_options?: SocketOptions) {
  let subscriptions = create_subscription_manager();
  const requests = create_promise_manager();
  // Exact correlation for live calls takes priority over any cancellation history.
  let awaiting_reply = new Set<string | number>();
  // Each occupied word records exactly which of 32 wire IDs may still receive one late reply.
  const cancelled = new Map<number, number>();
  let next_wire_id = 0;
  let closed: Error | undefined;

  // Create a WS client
  const socket = create_socket(
    host,
    (message, queued) => {
      if (message.type === "message") {
        subscriptions.handle(message);
      } else if (message.id !== null && !queued.has(message.id) && awaiting_reply.delete(message.id)) {
        requests.resolve(message);
      } else {
        const id = message.id;
        if (typeof id === "number" && Number.isSafeInteger(id) && id >= 0) {
          const word = Math.floor(id / 32);
          const bit = 1 << (id % 32);
          const bits = cancelled.get(word) ?? 0;
          if (bits & bit) {
            if (bits === bit) cancelled.delete(word);
            else cancelled.set(word, bits & ~bit);
            return undefined;
          }
        }
        // No outstanding request on this socket matches. Never guess or replay a mutation.
        return new Error("WebSocket disconnected: cannot correlate RPC reply", {
          cause: message.type === "error" ? message.value : undefined,
        });
      }
      return undefined;
    },
    (queued, error) => {
      awaiting_reply = new Set(queued.keys());
      cancelled.clear();
      subscriptions.clear(error ?? new Error("WebSocket disconnected"));
      subscriptions = create_subscription_manager();
      requests.reject_all(error ?? new Error("WebSocket disconnected before a reply was received"), queued);
    },
    socket_options,
  );

  const send_request = async (
    id: string | number,
    payload: RpcRequest,
    signal?: AbortSignal,
  ): Promise<RpcResponse<any>> => {
    if (closed) throw closed;
    signal?.throwIfAborted();
    const scope = payload[subscription_rpc];
    const setup_signal = scope?.stopping ? undefined : scope?.setup_signal;
    setup_signal?.throwIfAborted();
    // Independent callers can reuse an ID. Only this socket owns the wire namespace.
    const wire_id = next_wire_id++;
    const result = requests.wait_for(
      wire_id,
      scope && !scope.stopping
        ? (response) => {
            if (response.type === "ok" && !response.rounded_result && is_subscription_id(response.value)) {
              scope.owner = socket.connection();
              subscriptions.acknowledge(response.value, scope);
            }
          }
        : undefined,
    );
    const abort = () => {
      const unsent = socket.discard(wire_id);
      requests.reject(wire_id, signal?.reason);
      if (awaiting_reply.delete(wire_id) && !unsent) {
        const word = Math.floor(wire_id / 32);
        const bits = cancelled.get(word);
        if (bits === undefined && cancelled.size === 128) {
          socket.reset(new Error("WebSocket disconnected: cancellation history is full"));
        } else cancelled.set(word, (bits ?? 0) | (1 << (wire_id % 32)));
      }
    };
    signal?.addEventListener("abort", abort, { once: true });
    const stop_setup = () => {
      if (socket.discard(wire_id)) {
        awaiting_reply.delete(wire_id);
        requests.reject(wire_id, setup_signal?.reason);
      }
    };
    setup_signal?.addEventListener("abort", stop_setup, { once: true });
    try {
      const data = encode_request({
        ...payload,
        id: wire_id,
        "x-qubit-stream": scope && !scope.stopping ? 2 : undefined,
      });
      // A custom toJSON can synchronously abort or close the transport.
      if (scope?.stopping && (!scope.owner || scope.owner !== socket.connection())) {
        throw new Error("WebSocket disconnected");
      }
      if (scope?.stopping && !subscriptions.can_unsubscribe(scope)) throw new Error("Subscription ID was reused");
      setup_signal?.throwIfAborted();
      if (!closed && !signal?.aborted) {
        awaiting_reply.add(wire_id);
        socket.send(wire_id, data);
      }
    } catch (error) {
      awaiting_reply.delete(wire_id);
      requests.reject(wire_id, error);
    }
    try {
      const reply = await result;
      if (scope && !scope.stopping && reply.type === "ok" && reply.rounded_result)
        throw new Error("Invalid subscription ID in acknowledgement");
      return { ...reply, id };
    } finally {
      signal?.removeEventListener("abort", abort);
      setup_signal?.removeEventListener("abort", stop_setup);
    }
  };

  const subscribe = (
    id: string | number,
    on_data?: (value: any, item?: boolean) => void,
    on_disconnect?: (error: Error) => void,
    scope?: SubscriptionScope,
  ) => {
    if (closed) throw closed;
    return subscriptions.register(id, on_data, on_disconnect, scope);
  };

  return {
    close: () => {
      if (closed) return;
      closed = new Error("Transport is closed");
      awaiting_reply.clear();
      cancelled.clear();
      requests.reject_all(closed);
      subscriptions.clear();
      socket.close();
    },
    query: send_request,
    mutate: send_request,
    subscribe,
    for_subscription(this: Transport, setup_signal?: AbortSignal, on_ack?: SubscriptionScope["on_ack"]) {
      const scope: SubscriptionScope = { setup_signal, on_ack };
      return {
        mutate: (id, payload, signal) => this.mutate(id, { ...payload, [subscription_rpc]: scope }, signal),
        subscribe: (id, on_data, on_disconnect) => {
          if (!scope.owner || scope.owner !== socket.connection()) throw new Error("WebSocket disconnected");
          if (!this.subscribe) throw new Error("Transport does not support subscriptions");
          return this.subscribe(id, on_data, on_disconnect, scope);
        },
        query: (id, payload, signal) => {
          scope.stopping = true;
          return this.query(id, { ...payload, [subscription_rpc]: scope }, signal);
        },
      };
    },
  } satisfies Transport;
}
