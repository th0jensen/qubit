import type { StreamHandler } from "./handler/subscription";
import { create_payload } from "./jsonrpc";
import { type Handlers, type Plugins, create_path_builder } from "./path_builder";
import type { Transport } from "./transport";

const signal_tag = "@qubit-rs/client/call-signal";

/** A trailing option distinct from any JSON argument, including { signal: ... }. */
export function with_signal(signal: AbortSignal) {
  return { [Symbol.toStringTag]: signal_tag, signal } as const;
}
type SignalOption = ReturnType<typeof with_signal>;

// Keep the original handler signatures and add cancellable overloads on the proxy only.
export type Client<T, P = Record<never, never>> = T &
  (T extends Record<keyof T, (...args: any[]) => any>
    ? P & {
        [K in keyof T & ("query" | "mutate")]: T[K] extends (...args: infer A) => infer R
          ? (...args: [...A, SignalOption]) => R
          : never;
      }
    : { [K in keyof T]: Client<T[K], P> });

function subscription_error(cause: unknown) {
  if (cause instanceof Error) return cause;
  const message = cause && typeof cause === "object" && "message" in cause ? cause.message : undefined;
  const error = new Error(typeof message === "string" ? message : "Subscription failed", { cause });
  if (cause && typeof cause === "object" && "code" in cause) Object.assign(error, { code: cause.code });
  return error;
}

export function build_client<Server>(client: Transport): Client<Server>;
export function build_client<Server, TPlugins extends Plugins>(
  transport: Transport,
  plugins: TPlugins,
): Client<Server, Handlers<TPlugins>>;
export function build_client(client: Transport, plugins?: Plugins): unknown {
  let next_id = 0;

  async function send(
    method: string,
    sender: Transport["mutate"],
    args: unknown[],
    signal?: AbortSignal,
    on_ack?: (value: unknown) => void,
  ) {
    if (!Number.isSafeInteger(next_id)) throw new Error("RPC request IDs exhausted");
    const id = next_id++;
    const response = await sender(id, create_payload(id, method, args), signal, on_ack);
    if (!response || response.id !== id || response.type === "message") throw new Error("Malformed RPC response");
    if (response.type === "error") throw response.value;
    return response.value;
  }

  function unary(sender: Transport["query"]) {
    return (method: string[], ...args: unknown[]) => {
      const last = args.at(-1);
      let signal: AbortSignal | undefined;
      if (last && typeof last === "object" && Symbol.toStringTag in last && last[Symbol.toStringTag] === signal_tag) {
        signal = (args.pop() as SignalOption).signal;
      }
      return send(method.join("."), sender, args, signal);
    };
  }

  return create_path_builder({
    ...plugins,
    query: unary(client.query),
    mutate: unary(client.mutate),
    subscribe: (path: string[], ...args: unknown[]) => {
      const method = path.join(".");
      const handler = args.pop() as StreamHandler<unknown>;
      const { on_data, on_error, on_end } = typeof handler === "function" ? { on_data: handler } : handler;
      const stream = client.subscription_transport ?? client;
      const setup = new AbortController();
      let ended = false;
      let remove: (() => void) | undefined;
      let count = 0;
      let expected: number | undefined;
      let failure: Error | undefined;
      let unsubscribe: (() => void) | undefined;

      function finish(error?: Error, remote = false) {
        if (ended) return;
        ended = true;
        setup.abort();
        remove?.();
        if (!remote) unsubscribe?.();
        if (error) on_error?.(error);
        else on_end?.();
      }
      function acknowledge(id: unknown) {
        if (remove) return;
        if (typeof id !== "string" && !(typeof id === "number" && Number.isSafeInteger(id) && id >= 0)) {
          throw new Error("Invalid subscription ID in acknowledgement");
        }
        if (!stream.subscribe) throw new Error("Client does not support subscriptions");
        // Claim the ID before sending any cleanup: a duplicate may belong to a live stream.
        remove = stream.subscribe(
          id,
          (data, item) => {
            if (setup.signal.aborted) return;
            if (!item && data !== null && typeof data === "object" && data.close_stream === id) {
              if (
                !Number.isSafeInteger(data.count) ||
                data.count < count ||
                (expected !== undefined && expected !== data.count)
              ) {
                return finish(new Error("Invalid subscription close count"));
              }
              expected = data.count;
              if (data.error) failure = subscription_error(data.error);
            } else {
              count++;
              try {
                on_data?.(data);
              } catch (cause) {
                return finish(subscription_error(cause));
              }
            }
            if (count === expected) finish(failure, true);
          },
          (error) => finish(error, true),
        );
        unsubscribe = () => send(`${method}_unsub`, stream.query, [id]).catch(() => {});
        if (ended) {
          remove();
          if (expected === undefined) unsubscribe();
        } else if (setup.signal.aborted) finish();
      }

      // Custom transports may only return the acknowledgement through the promise.
      const start = stream.subscribe
        ? send(method, stream.mutate, args, setup.signal, acknowledge)
        : Promise.reject(new Error("Client does not support subscriptions"));
      start.then(acknowledge).catch((cause) => {
        if (setup.signal.aborted && cause === setup.signal.reason) finish();
        else finish(subscription_error(cause));
      });
      return () => {
        // A queued setup aborts locally. A sent one can still reject or need an unsubscribe.
        if (remove) finish();
        else setup.abort();
      };
    },
  });
}
