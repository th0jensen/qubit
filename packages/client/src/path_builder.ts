/**
 * A handler function which must always take the path, represented as an array of strings.
 */
export type HandlerFn<TArgs extends any[], TReturn> = (path: string[], ...args: TArgs) => TReturn;

/**
 * Strips the `path` parameter (first parameter) from a `HandlerFn`. This represents the function
 * that is exposed to the end-user.
 */
type StripPath<F> = F extends HandlerFn<infer TArgs, infer TReturn> ? (...args: TArgs) => TReturn : never;

export const reserved_plugin_names = ["query", "mutate", "subscribe", "bind", "call", "apply", "then"] as const;
type HandlerMap = Record<string, HandlerFn<any[], any>>;
// A string index signature alone cannot prove that a plugin exists at a particular key.
export type PluginKey<K> = string extends K ? never : K extends (typeof reserved_plugin_names)[number] ? never : K;

/**
 * Plugins take the path as their first argument. They cannot shadow RPC operations or native call methods,
 * or make a route thenable.
 */
export type Plugins = HandlerMap & { [K in (typeof reserved_plugin_names)[number]]?: never };

/**
 * For all available handlers, will produce a handler that has the `path` parameter stripped from
 * it.
 */
export type Handlers<THandlers extends Plugins> = {
  [K in keyof THandlers as PluginKey<K>]: StripPath<THandlers[K]>;
};

/** A property extends the route. Calling it instead invokes its handler on the parent path. */
export function create_path_builder<TOut>(handlers: Partial<HandlerMap>): TOut {
  function branch(path: readonly string[], target: object = {}): object {
    return new Proxy(target, {
      get(target, property) {
        if (typeof property !== "string") return Reflect.get(target, property);
        const child = [...path, property];
        const handler = path.length && Object.hasOwn(handlers, property) && handlers[property];
        if (handler) return branch(child, (...args: unknown[]) => handler([...path], ...args));
        // Saved operations and plugins are still functions, including call/apply/bind.
        if (typeof target === "function" && (property === "call" || property === "apply" || property === "bind")) {
          return branch(child, target[property].bind(target));
        }
        return branch(child);
      },
    });
  }
  return branch([]) as TOut;
}
