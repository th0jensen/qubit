import { type SignalOption, take_signal } from "./call_options";
import type { Mutation, Query, Subscription } from "./handler";
import type { StreamHandler, StreamHandlers } from "./handler/subscription";
import { create_payload, is_subscription_id } from "./jsonrpc";
import {
  type Handlers,
  type PluginKey,
  type Plugins,
  create_path_builder,
  reserved_plugin_names,
} from "./path_builder";
import type { Transport } from "./transport";

// ESM and CommonJS clients can use the same transport, even when the transport is frozen.
const ids_key = Symbol.for("@qubit-rs/client/transport-request-ids");
const registry = globalThis as typeof globalThis & { [ids_key]?: WeakMap<Transport, number> };
registry[ids_key] ??= new WeakMap();
const next_request_id = registry[ids_key];

/**
 * Destructure user handlers, and ensure that they all exist.
 */
function get_handlers(handler: StreamHandler<unknown>): StreamHandlers<unknown> {
  let on_data = (_: unknown) => {};
  let on_error = (_: Error) => {};
  let on_end = () => {};

  if (typeof handler === "function") {
    on_data = handler;
  } else {
    if (handler?.on_data) {
      on_data = handler.on_data;
    }
    if (handler?.on_error) {
      on_error = handler.on_error;
    }
    if (handler?.on_end) {
      on_end = handler.on_end;
    }
  }

  return { on_data, on_error, on_end };
}

function subscription_error(cause: unknown): Error {
  if (cause instanceof Error) return cause;
  const message = cause && typeof cause === "object" && "message" in cause ? cause.message : undefined;
  return new Error(typeof message === "string" ? message : "Subscription failed", { cause });
}

/**
 * Determines if the provided type has a nested object, or is just made up of functions.
 */
type HasNestedObject<T> = {
  [K in keyof T & string]: T[K] extends (...args: any[]) => any ? T[K] : never;
};
type AtEdge<T, Yes, No> = T extends HasNestedObject<T> ? Yes : No;

// JSON-RPC has no width tags. The generator flags results that can also
// contain pointer-sized integers, otherwise u32 and float stay number.
export type RpcValue<T, Sizes extends boolean = false> = T extends bigint
  ? number | bigint
  : T extends number
    ? true extends Sizes
      ? T | bigint
      : T
    : T extends (infer Item)[]
      ? Item[] extends T
        ? RpcValue<Item, Sizes>[]
        : RpcFields<T, Sizes>
      : T extends object
        ? RpcFields<T, Sizes>
        : T;

// Map tuples positionally, but defer ordinary array elements above. Mapping
// JsonValue[] as a tuple eagerly expands its recursive union in TypeScript.
type RpcFields<T, Sizes extends boolean> = { [K in keyof T]: RpcValue<T[K], Sizes> };

// A size in one parameter must not widen the other parameters or the result.
type RpcArgs<A extends unknown[], I extends number> = {
  [K in keyof A]: RpcValue<A[K], K extends `${I}` ? true : false>;
};

type RpcServer<T> = T extends Query<infer A, infer R, infer S, infer I>
  ? Query<RpcArgs<A, I>, RpcValue<R, S>>
  : T extends Mutation<infer A, infer R, infer S, infer I>
    ? Mutation<RpcArgs<A, I>, RpcValue<R, S>>
    : T extends Subscription<infer A, infer R, infer S, infer I>
      ? Subscription<RpcArgs<A, I>, RpcValue<R, S>>
      : { [K in keyof T]: RpcServer<T[K]> };

/**
 * Add transport cancellation and plugins to the proxy, not to the handler contract.
 */
type ProxyClient<TServer, TPlugins extends Plugins> = AtEdge<
  TServer,
  {
    [K in keyof TServer & ("query" | "mutate")]: TServer[K] extends (...args: infer A) => infer R
      ? (...args: [...A, SignalOption]) => R
      : never;
  } & { [K in keyof TPlugins as PluginKey<K>]: TPlugins[K] },
  { [K in keyof TServer]: ProxyClient<TServer[K], TPlugins> }
> &
  TServer;

export type Client<Server, P extends Plugins = Record<never, never>> = ProxyClient<RpcServer<Server>, P>;
type TaggedTransport = Transport & { readonly tagged: true };

/**
 * Build a new client for a server.
 */
export function build_client<Server>(client: TaggedTransport): ProxyClient<Server, Record<never, never>>;
export function build_client<Server>(client: Transport): Client<Server>;
/**
 * Build a new client and inject the following plugins.
 */
export function build_client<Server, TPlugins extends Plugins>(
  transport: TaggedTransport,
  plugins: TPlugins,
): ProxyClient<Server, Handlers<TPlugins>>;
export function build_client<Server, TPlugins extends Plugins>(
  transport: Transport,
  plugins: TPlugins,
): Client<Server, Handlers<TPlugins>>;
export function build_client(client: Transport, plugins?: Plugins): unknown {
  for (const name of reserved_plugin_names) {
    if (plugins && Object.hasOwn(plugins, name)) throw new TypeError(`Reserved plugin name: ${name}`);
  }

  async function send(
    method: string[],
    sender: Transport["query"],
    args: unknown,
    signal?: AbortSignal,
  ): Promise<unknown> {
    const id = next_request_id.get(client) ?? 0;
    next_request_id.set(client, id + 1);

    const payload = create_payload(id, method.join("."), args);
    const response = await sender(id, payload, signal);

    if (response === null) {
      throw new Error("malformed response from the API");
    }
    if (response.type !== "ok") {
      // API returned an error, pass it on
      throw response.value;
    }

    return response.value;
  }

  return create_path_builder({
    ...(plugins ?? {}),
    query: (method, ...args: unknown[]) => {
      return send(method, client.query, args, take_signal(args));
    },
    mutate: async (method, ...args: unknown[]) => {
      return send(method, client.mutate, args, take_signal(args));
    },
    subscribe: (method, ...args: unknown[]) => {
      const { on_data, on_error, on_end } = get_handlers(args.pop() as StreamHandler<unknown>);
      const controller = new AbortController();
      let ended = false;
      let registering = false;
      let acknowledged = false;
      let count = 0;
      let required_count: number | null = null;
      let remove: (() => void) | undefined;
      let cleanup: (() => void) | undefined;
      const stream = client.for_subscription?.(controller.signal, own) ?? client;
      function disconnect(error: Error) {
        // Once every declared item arrived, only local callbacks remain outstanding.
        if (ended || count === required_count) return;
        ended = true;
        cleanup = undefined; // The lost socket has no remote subscription to cancel.
        queueMicrotask(() => {
          remove?.();
          on_error(error);
        });
      }
      function own(id: string | number, release?: () => void, loss?: AbortSignal) {
        acknowledged = true;
        loss?.addEventListener("abort", () => disconnect(loss.reason), { once: true });
        cleanup = () => {
          cleanup = undefined;
          (remove ?? release)?.();
          if (required_count === null) {
            const unsubscribe_method = [...method.slice(0, -1), `${method.at(-1)}_unsub`];
            send(unsubscribe_method, stream.query, [id]).catch(() => {});
          }
        };
        if (ended) cleanup();
      }
      function finish(error?: Error) {
        if (ended) return;
        ended = true;
        controller.abort();
        if (!registering) cleanup?.();
        const notify = () => (error ? on_error(error) : on_end());
        // Synchronous replay must return its removal handle and clean up before
        // user terminal callbacks run (they may stop, close or throw).
        if (registering) queueMicrotask(notify);
        else notify();
      }
      send(method, stream.mutate, args)
        .then((subscription_id) => {
          let pending = 0;
          let terminal_error: Error | undefined;

          if (!is_subscription_id(subscription_id)) throw new Error("Invalid subscription ID in acknowledgement");
          if (!acknowledged) own(subscription_id);
          if (ended) return;

          if (!stream.subscribe) {
            throw new Error("client does not support subscriptions");
          }

          // Subscribe to incoming requests
          registering = true;
          try {
            remove = stream.subscribe(
              subscription_id,
              (data, item) => {
                if (ended || count === required_count) return;
                if (
                  !item &&
                  data !== null &&
                  typeof data === "object" &&
                  "close_stream" in data &&
                  data.close_stream === subscription_id
                ) {
                  if (
                    !Number.isSafeInteger(data.count) ||
                    data.count < count ||
                    (required_count !== null && required_count !== data.count)
                  ) {
                    // An invalid terminal cannot confirm remote completion, even after an earlier close.
                    required_count = null;
                    finish(new Error("Invalid subscription close count"));
                    return;
                  }
                  required_count = data.count;
                  if (data.error) terminal_error = subscription_error(data.error);
                } else {
                  // Keep a count of incoming messages
                  count += 1;

                  try {
                    const result: unknown = on_data(data);
                    if (typeof (result as PromiseLike<unknown> | undefined)?.then === "function") {
                      pending++;
                      Promise.resolve(result).then(
                        () => {
                          if (--pending === 0 && count === required_count) finish(terminal_error);
                        },
                        (error) => finish(subscription_error(error)),
                      );
                    }
                  } catch (error) {
                    finish(subscription_error(error));
                    return;
                  }
                }

                if (count === required_count && pending === 0) {
                  finish(terminal_error);
                }
              },
              disconnect,
            );
          } finally {
            registering = false;
            if (ended) cleanup?.();
          }
        })
        .catch((error) => {
          if (!ended) finish(subscription_error(error));
        });

      return () => finish();
    },
  });
}
