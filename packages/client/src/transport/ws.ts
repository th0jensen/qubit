import type { Transport } from ".";
import type { RpcRequest, RpcResponse } from "../jsonrpc";
import { type SocketOptions, create_promise_manager, create_socket, create_subscription_manager } from "../util";

export function ws(host: string, socket_options?: SocketOptions) {
  const subscriptions = create_subscription_manager();
  const requests = create_promise_manager();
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
    socket_options,
  );

  const send_request = async (
    id: string | number,
    payload: RpcRequest,
    signal?: AbortSignal,
  ): Promise<RpcResponse<any>> => {
    if (closed) throw closed;
    signal?.throwIfAborted();
    const result = requests.wait_for(id);
    const abort = () => {
      socket.discard(id);
      requests.reject(id, signal?.reason);
    };
    signal?.addEventListener("abort", abort, { once: true });
    try {
      const data = JSON.stringify(payload);
      // A custom toJSON can synchronously abort or close the transport.
      if (!closed && !signal?.aborted) socket.send(id, data);
    } catch (error) {
      requests.reject(id, error);
    }
    try {
      return await result;
    } finally {
      signal?.removeEventListener("abort", abort);
    }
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
    subscribe: (id, on_data) => {
      if (closed) throw closed;
      if (on_data) {
        // Subscribe to the events
        subscriptions.register(id, on_data);
      }

      // Return an unsubscribe handler
      return () => {
        // Remove the subscription
        subscriptions.remove(id);
      };
    },
  } satisfies Transport;
}
