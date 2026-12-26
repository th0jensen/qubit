import type { Transport } from ".";
import type { RpcRequest, RpcResponse } from "../jsonrpc";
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
      subscriptions.clear();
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
    // Independent callers can reuse an ID. Only this socket owns the wire namespace.
    const wire_id = next_wire_id++;
    const result = requests.wait_for(wire_id);
    const abort = () => {
      socket.discard(wire_id);
      requests.reject(wire_id, signal?.reason);
    };
    signal?.addEventListener("abort", abort, { once: true });
    try {
      const data = JSON.stringify({ ...payload, id: wire_id });
      // A custom toJSON can synchronously abort or close the transport.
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

  const subscribe = (id: string | number, on_data?: (value: any) => void) => {
    if (closed) throw closed;
    const owner = subscriptions;
    if (on_data) owner.register(id, on_data);
    return () => owner.remove(id);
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
    for_subscription: () => {
      let owner: WebSocket | undefined;
      return {
        mutate: send_request,
        subscribe: (id, on_data) => {
          owner = socket.connection();
          return subscribe(id, on_data);
        },
        query: (id, payload) => {
          // Subscription IDs belong to the connection that acknowledged setup.
          if (!owner || owner !== socket.connection()) return Promise.reject(new Error("WebSocket disconnected"));
          return send_request(id, payload);
        },
      };
    },
  } satisfies Transport;
}
