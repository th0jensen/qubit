// A type-only hint: JSON-RPC may decode a pointer-sized `number` as bigint.
declare const sizes: unique symbol;
export type SizeHint<S extends boolean> = { readonly [sizes]?: S };

export type { Query } from "./query";
export type { Mutation } from "./mutation";
export type {
  Subscription,
  StreamHandler,
  StreamUnsubscribe,
} from "./subscription";
