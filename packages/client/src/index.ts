export * from "./transport";
export * from "./handler";
export { type Client, build_client, with_signal } from "./client";
export type { Plugins, HandlerFn } from "./path_builder";

/** Ordinary JSON has no integer width. Use true when number may also denote a Rust size. */
export type RpcOutput<T, Sizes extends boolean = false> = T extends bigint
  ? number | bigint
  : T extends number
    ? true extends Sizes
      ? T | bigint
      : T
    : T extends (infer Item)[]
      ? Item[] extends T
        ? RpcOutput<Item, Sizes>[]
        : RpcFields<T, Sizes>
      : T extends object
        ? RpcFields<T, Sizes>
        : T;

// Keep tuple positions while deferring recursive array elements above.
type RpcFields<T, Sizes extends boolean> = { [K in keyof T]: RpcOutput<T[K], Sizes> };
