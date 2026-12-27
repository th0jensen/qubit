/**
 * A handler function which must always take the path, represented as an array of strings.
 */
export type HandlerFn<TArgs extends any[], TReturn> = (path: string[], ...args: TArgs) => TReturn;

/**
 * Strips the `path` parameter (first parameter) from a `HandlerFn`. This represents the function
 * that is exposed to the end-user.
 */
type StripPath<F> = F extends HandlerFn<infer TArgs, infer TReturn> ? (...args: TArgs) => TReturn : never;

/**
 * A collection of plugins, meaning handlers that include the path parameter.
 */
export type Plugins = Record<string, HandlerFn<any[], any>>;

/**
 * For all available handlers, will produce a handler that has the `path` parameter stripped from
 * it.
 */
export type Handlers<THandlers extends Plugins> = {
  [K in keyof THandlers]: StripPath<THandlers[K]>;
};

/** A property extends the route. Calling it instead invokes its handler on the parent path. */
export function create_path_builder<TOut, THandlers extends Plugins>(handlers: THandlers): TOut {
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
