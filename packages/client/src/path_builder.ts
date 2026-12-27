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

/** Reusing a router must not change a sibling's request or unsubscribe path. */
export function create_path_builder(handlers: Plugins, path: string[] = []): object {
  return new Proxy(
    {},
    {
      get(_, key) {
        if (typeof key !== "string") return undefined;
        const handler = handlers[key];
        if (path.length && Object.hasOwn(handlers, key) && handler) {
          return (...args: unknown[]) => handler([...path], ...args);
        }
        return create_path_builder(handlers, [...path, key]);
      },
    },
  );
}
