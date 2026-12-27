import { http, type HttpOptions, type SocketOptions, type Transport, ws } from ".";

export type MultiOptions = {
  ws?: SocketOptions;
  http?: HttpOptions;
};

/**
 * Transport that combines both `http` for query and mutate, and `ws` for subscriptions.
 */
export function multi(host: string, options?: MultiOptions) {
  const http_client = http(host, options?.http);
  const ws_client = ws(host, options?.ws);

  return {
    query: http_client.query,
    mutate: http_client.mutate,
    subscription_transport: ws_client,
    subscribe: ws_client.subscribe,
    close: () => {
      http_client.close();
      ws_client.close();
    },
  } satisfies Transport;
}
