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

/** An operation name can also be a route segment, so keep its callable target behind the proxy. */
export function create_path_builder(handlers: Plugins, path: string[] = []): object {
  const key = path.at(-1);
  const handler = path.length > 1 && key !== undefined && Object.hasOwn(handlers, key) && handlers[key];
  const target = handler ? (...args: unknown[]) => handler(path.slice(0, -1), ...args) : {};
  return new Proxy(target, {
    get(_, segment) {
      if (typeof segment !== "string") return undefined;
      return create_path_builder(handlers, [...path, segment]);
    },
  });
}
