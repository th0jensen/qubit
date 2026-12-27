import type { Transport } from ".";
import {
  type RpcRequest,
  type RpcResponse,
  type SubscriptionScope,
  encode_request,
  subscription_rpc,
} from "../jsonrpc";
import { type SocketOptions, create_promise_manager, create_socket, create_subscription_manager } from "../util";

export function ws(host: string, socket_options?: SocketOptions) {
  let subscriptions = create_subscription_manager();
  const requests = create_promise_manager();
  let next_wire_id = 0;
  let closed: Error | undefined;

  // Create a WS client
  const socket = create_socket(
    host,
    (message) => {
      if (message.type === "message") {
        subscriptions.handle(message);
      } else if ("id" in message) {
        requests.resolve(message);
      }
    },
    (queued) => {
      subscriptions.clear(new Error("WebSocket disconnected"));
      subscriptions = create_subscription_manager();
      requests.reject_all(new Error("WebSocket disconnected before a reply was received"), queued);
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
    // Independent callers can reuse an ID. Only this socket owns the wire namespace.
    const wire_id = next_wire_id++;
    const result = requests.wait_for(
      wire_id,
      scope && !scope.stopping
        ? (response) => {
            if (response.type === "ok" && (typeof response.value === "number" || typeof response.value === "string")) {
              scope.owner = socket.connection();
              subscriptions.acknowledge(response.value, scope);
            }
          }
        : undefined,
    );
    const abort = () => {
      socket.discard(wire_id);
      requests.reject(wire_id, signal?.reason);
    };
    signal?.addEventListener("abort", abort, { once: true });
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
      if (!closed && !signal?.aborted) socket.send(wire_id, data);
    } catch (error) {
      requests.reject(wire_id, error);
    }
    try {
      return { ...(await result), id };
    } finally {
      signal?.removeEventListener("abort", abort);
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
      requests.reject_all(closed);
      subscriptions.clear();
      socket.close();
    },
    query: send_request,
    mutate: send_request,
    subscribe,
    for_subscription(this: Transport) {
      const scope: SubscriptionScope = {};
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
