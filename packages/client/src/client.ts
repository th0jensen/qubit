import { type SignalOption, take_signal } from "./call_options";
import type { StreamHandler, StreamHandlers } from "./handler/subscription";
import { create_payload } from "./jsonrpc";
import { type Handlers, type Plugins, create_path_builder } from "./path_builder";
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
  [K in keyof T]: T[K] extends (...args: any[]) => any ? T[K] : never;
};
type AtEdge<T, Yes, No> = T extends HasNestedObject<T> ? Yes : No;

/**
 * Add transport cancellation and plugins to the proxy, not to the handler contract.
 */
export type Client<TServer, TPlugins extends Plugins = Record<never, never>> = AtEdge<
  TServer,
  {
    [K in keyof TServer & ("query" | "mutate")]: TServer[K] extends (...args: infer A) => infer R
      ? (...args: [...A, SignalOption]) => R
      : never;
  } & TPlugins,
  { [K in keyof TServer]: Client<TServer[K], TPlugins> }
> &
  TServer;

/**
 * Build a new client for a server.
 */
export function build_client<Server>(client: Transport): Client<Server>;
/**
 * Build a new client and inject the following plugins.
 */
export function build_client<Server, TPlugins extends Plugins>(
  transport: Transport,
  plugins: TPlugins,
): Client<Server, Handlers<TPlugins>>;
export function build_client<Server, TPlugins extends Plugins>(
  client: Transport,
  plugins?: TPlugins,
): Client<Server, Handlers<TPlugins>> {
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
      const stream = client.for_subscription?.() ?? client;
      const setup = send(method, stream.mutate, args)
        .then((subscription_id) => {
          let count = 0;
          let required_count: number | null = null;
          let terminal_error: Error | undefined;

          // Result should be a subscription ID
          if (typeof subscription_id !== "string" && typeof subscription_id !== "number") {
            throw new Error("cannot subscribe to subscription");
          }

          if (!stream.subscribe) {
            throw new Error("client does not support subscriptions");
          }

          // Subscribe to incoming requests
          const remove = stream.subscribe(
            subscription_id,
            (data, item) => {
              if (ended) return;
              if (
                !item &&
                data !== null &&
                typeof data === "object" &&
                "close_stream" in data &&
                data.close_stream === subscription_id
              ) {
                // Prepare to start closing the subscription
                required_count = data.count;
                if (data.error) terminal_error = subscription_error(data.error);
              } else {
                // Keep a count of incoming messages
                count += 1;

                // Forward the response onto the user
                if (on_data) {
                  on_data(data);
                }
              }

              if (count === required_count) {
                // The expected amount of messages have been recieved, so it is safe to terminate the connection
                unsubscribe();
              }
            },
            (error) => {
              if (ended) return;
              ended = true;
              // Claim every stream on the lost socket before user callbacks can stop siblings.
              queueMicrotask(() => on_error(error));
            },
          );
          return () => {
            remove();
            if (required_count === null) {
              // Manual stop ends the stream locally. A failed remote cleanup cannot end it again.
              const unsubscribe_method = [...method.slice(0, -1), `${method.at(-1)}_unsub`];
              send(unsubscribe_method, stream.query, [subscription_id]).catch(() => {});
            }
            if (terminal_error) on_error(terminal_error);
            else on_end();
          };
        })
        .catch((error) => {
          on_error(subscription_error(error));
        });

      let ended = false;
      const unsubscribe = () => {
        if (ended) return;
        ended = true;
        setup.then((cleanup) => cleanup?.());
      };

      return unsubscribe;
    },
  });
}
