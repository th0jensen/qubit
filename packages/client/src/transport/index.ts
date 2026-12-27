import type { RpcRequest, RpcResponse, SubscriptionScope } from "../jsonrpc";

export { ws } from "./ws";
export { http, type HttpOptions } from "./http";
export { plain_http } from "./plain_http";
export { multi, type MultiOptions } from "./multi";
export type { SocketOptions } from "../util";

export type ClientBuilder<Server> = (host: string) => Server;

/**
 * Interface required for a transport.
 */
export type Transport = {
  /** Tagged plain HTTP preserves the generated distinction between number and bigint. */
  readonly tagged?: boolean;
  /** Select the setup, notification and teardown operations for one subscription. */
  for_subscription?: (
    setup_signal?: AbortSignal,
    on_ack?: SubscriptionScope["on_ack"],
  ) => Pick<Transport, "mutate" | "subscribe" | "query">;
  /** Permanently close this transport and release its resources, if it owns any. */
  close?: () => void;
  /**
   * Make a request that is a query, meaning that it is safe to be cached.
   */
  query: (id: string | number, payload: RpcRequest, signal?: AbortSignal) => Promise<RpcResponse<unknown> | null>;
  /**
   * Make a request that is a mutation, meaning that it should not be cached.
   */
  mutate: (id: string | number, payload: RpcRequest, signal?: AbortSignal) => Promise<RpcResponse<unknown> | null>;
  /**
   * Start a subscription, calling `on_data` for every message from the server. An unsubscribe
   * method must be returned, which must terminate the subscription when called.
   * Pass `true` as the second callback argument for explicit data frames, even
   * when their value looks like a legacy close marker.
   */
  subscribe?: (
    id: string | number,
    on_data?: (value: any, item?: boolean) => void,
    on_disconnect?: (error: Error) => void,
    scope?: SubscriptionScope,
  ) => () => void;
};
