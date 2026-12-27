import type { Transport } from ".";
import { type RpcResponse, encode_request, parse_response } from "../jsonrpc";
import { type SocketOptions, create_socket, create_subscription_manager } from "../util";

const capacity = 1024;

export function ws(host: string, socket_options?: SocketOptions) {
  const subscriptions = create_subscription_manager();
  const pending = new Map<
    number,
    {
      setup: boolean;
      reply: (response: RpcResponse<unknown>) => void;
      reject: (error: unknown) => void;
    }
  >();
  const cancelled = new Set<number>();
  let next_id = 0;
  let closed: Error | undefined;

  function disconnect(error: Error) {
    cancelled.clear();
    for (const [id, call] of pending) {
      if (!socket.queue.has(id)) call.reject(error);
    }
    subscriptions.clear(error);
  }

  const socket = create_socket(
    host,
    (data) => {
      const message = parse_response(data, (id) => pending.get(id)?.setup === true);
      if (message?.type === "message") return subscriptions.handle(message);
      if (message && typeof message.id === "number" && !socket.queue.has(message.id)) {
        const call = pending.get(message.id);
        if (call) return call.reply(message);
        if (cancelled.delete(message.id)) return;
      }
      socket.disconnect(
        new Error("WebSocket disconnected: cannot correlate RPC reply", {
          cause: message?.type === "error" ? message.value : undefined,
        }),
      );
    },
    disconnect,
    socket_options,
  );

  const request: Transport["mutate"] = async (id, payload, signal, on_ack) => {
    if (closed) throw closed;
    signal?.throwIfAborted();
    // Different clients sharing this transport may use the same request ID.
    const wire = next_id++;
    const data = encode_request({ ...payload, id: wire, ...(on_ack && { "x-qubit-stream": 2 }) });
    if (closed) throw closed;
    signal?.throwIfAborted();
    if (pending.size + cancelled.size >= capacity) throw new Error("WebSocket request capacity exhausted");

    return new Promise((resolve, reject) => {
      function release() {
        pending.delete(wire);
        signal?.removeEventListener("abort", abort);
      }
      function abort() {
        if (!socket.queue.delete(wire)) {
          // A sent setup still needs its acknowledgement to unsubscribe remotely.
          if (on_ack) return;
          cancelled.add(wire);
        }
        release();
        reject(signal?.reason);
      }
      pending.set(wire, {
        setup: !!on_ack,
        reject(error) {
          release();
          reject(error);
        },
        reply(message) {
          release();
          try {
            if (message.type === "ok") on_ack?.(message.value);
            resolve({ ...message, id });
          } catch (error) {
            reject(error);
          }
        },
      });
      signal?.addEventListener("abort", abort, { once: true });
      socket.send(wire, data);
    });
  };

  return {
    query: request,
    mutate: request,
    subscribe: (id, data, lost) => {
      if (closed) throw closed;
      return subscriptions.register(id, data, lost);
    },
    close() {
      if (closed) return;
      closed = new Error("Transport is closed");
      socket.close();
      disconnect(closed);
    },
  } satisfies Transport;
}
