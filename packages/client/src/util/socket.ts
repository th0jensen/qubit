export type SocketOptions = { WebSocket: unknown };

export function create_socket(
  host: string,
  on_message: (data: string) => void,
  on_disconnect: (error: Error) => void,
  options?: SocketOptions,
) {
  const WS = (options?.WebSocket ?? WebSocket) as typeof WebSocket;
  const queue = new Map<number, string>();
  let active: WebSocket | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let closed = false;
  let delay = 500;
  let retire: () => void;

  function connect() {
    const peer = new WS(host);
    function open() {
      active = peer;
      delay = 500;
      for (const [id, data] of queue) {
        if (active !== peer) break;
        queue.delete(id);
        send(id, data);
      }
    }
    function message(event: MessageEvent) {
      on_message(event.data);
    }
    function lost() {
      disconnect(new Error("WebSocket disconnected"));
    }
    peer.addEventListener("open", open);
    peer.addEventListener("message", message);
    peer.addEventListener("close", lost);
    peer.addEventListener("error", lost);
    retire = () => {
      retire = () => {};
      active = undefined;
      peer.removeEventListener("open", open);
      peer.removeEventListener("message", message);
      peer.removeEventListener("close", lost);
      peer.removeEventListener("error", lost);
      // Node's ws emits an error when closing a connecting socket.
      if (peer.readyState === 0) {
        const ignore = () => {};
        peer.addEventListener("error", ignore);
        peer.addEventListener("close", () => peer.removeEventListener("error", ignore), { once: true });
      }
      if (peer.readyState !== 3) peer.close();
    };
  }

  function disconnect(error: Error) {
    retire();
    if (closed) return;
    timer = setTimeout(connect, delay);
    delay = Math.min(30000, delay * 2);
    on_disconnect(error);
  }

  function send(id: number, data: string) {
    if (!active) return void queue.set(id, data);
    try {
      active.send(data);
    } catch (cause) {
      disconnect(new Error("WebSocket disconnected during send", { cause }));
    }
  }

  connect();
  return {
    send,
    disconnect,
    queue,
    close() {
      closed = true;
      clearTimeout(timer);
      queue.clear();
      retire();
    },
  };
}
