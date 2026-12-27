import { http, type HttpOptions, type SocketOptions, type Transport, ws } from ".";
import { subscription_rpc } from "../jsonrpc";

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
      const signal = init?.signal ? AbortSignal.any([lifetime.signal, init.signal]) : lifetime.signal;
      return fetch_impl(input, { ...init, signal });
    },
  });
  const ws_client = ws(host, options?.ws);

  return {
    close: () => {
      lifetime.abort(new Error("Transport is closed"));
      ws_client.close();
    },
    query: (id, payload, signal?: AbortSignal) =>
      (payload[subscription_rpc] ? ws_client : http_client).query(id, payload, signal),
    mutate: (id, payload, signal?: AbortSignal) =>
      (payload[subscription_rpc] ? ws_client : http_client).mutate(id, payload, signal),
    subscribe: ws_client.subscribe,
    for_subscription: ws_client.for_subscription,
  } satisfies Transport;
}
