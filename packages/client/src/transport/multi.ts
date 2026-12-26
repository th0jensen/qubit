import { http, type HttpOptions, type SocketOptions, type Transport, ws } from ".";

export type MultiOptions = {
  ws?: SocketOptions;
  http?: HttpOptions;
};

/**
 * Transport that combines both `http` for query and mutate, and `ws` for subscriptions.
 */
export function multi(host: string, options?: MultiOptions) {
  const lifetime = new AbortController();
  const fetch_impl = options?.http?.fetch ?? fetch;
  const http_client = http(host, {
    fetch: (input, init) => {
      lifetime.signal.throwIfAborted();
      return fetch_impl(input, { ...init, signal: lifetime.signal });
    },
  });
  const ws_client = ws(host, options?.ws);

  return {
    close: () => {
      lifetime.abort(new Error("Transport is closed"));
      ws_client.close();
    },
    query: (id, payload) => {
      return http_client.query(id, payload);
    },
    mutate: (id, payload) => {
      return http_client.mutate(id, payload);
    },
    subscribe: (id, on_data) => {
      return ws_client.subscribe(id, on_data);
    },
  } satisfies Transport;
}
