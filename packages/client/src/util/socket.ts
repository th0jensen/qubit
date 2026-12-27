import { type RpcResponse, parse_response } from "../jsonrpc";

export type SocketOptions = {
  WebSocket: unknown; // TODO: Work out how to properly type this
};

export function create_socket(
  host: string,
  on_message: (message: RpcResponse<unknown>, queued: ReadonlyMap<string | number, string>) => Error | undefined,
  on_disconnect: (queued: ReadonlyMap<string | number, string>, error?: Error) => void,
  options?: SocketOptions,
) {
  /** Track whether the socket has been opened. */
  let socket_open = false;
  let next_timeout = 0.5;

  /** Queue of requests that were made before the socket was opened. */
  const queue = new Map<string | number, string>();

  // TODO: Type this
  const WS: any = options?.WebSocket || WebSocket;

  let socket: WebSocket | undefined;
  let retry: ReturnType<typeof setTimeout> | undefined;

  function new_socket() {
    const current: WebSocket = new WS(host);
    socket = current;

    current.addEventListener("open", () => {
      if (current !== socket) return;
      socket_open = true;
      next_timeout = 0.5; // Reset timeout

      // Run through the items in the queue and send them off
      for (const [id, payload] of queue) {
        queue.delete(id);
        current.send(payload);
      }
    });

    current.addEventListener("message", (e) => {
      if (current !== socket) return;
      const message = parse_response(e.data);
      const error = message
        ? on_message(message, queue)
        : new Error("WebSocket disconnected: malformed WebSocket response");
      if (error) {
        disconnect(error);
        current.close();
      }
    });

    current.addEventListener("close", () => disconnect());
    function disconnect(error?: Error) {
      if (current !== socket) return;
      socket = undefined;
      // Start attempting to re-open the socket
      socket_open = false;
      on_disconnect(queue, error);

      retry = setTimeout(() => {
        retry = undefined;
        // Increase the timeout
        next_timeout *= 2;

        // Try re-create the socket
        new_socket();

        // TODO: Re-subscribe to subscriptions
      }, next_timeout * 1000);
    }
  }

  new_socket();

  function connection() {
    if (!socket_open || !socket || socket.readyState >= 2) return undefined;
    return socket;
  }

  return {
    connection,
    close: () => {
      clearTimeout(retry);
      queue.clear();
      const current = socket;
      socket = undefined;
      current?.close();
    },
    discard: (id: string | number) => queue.delete(id),
    send: (id: string | number, payload: string) => {
      const current = connection();
      if (!current) {
        // Queue the request up for when the socket opens
        queue.set(id, payload);
      } else {
        current.send(payload);
      }
    },
  };
}
