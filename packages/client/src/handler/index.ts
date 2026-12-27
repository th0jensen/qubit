// A well-known symbol keeps the type-only hint shared across ESM and CommonJS declarations.
export type SizeHint<S extends boolean> = { readonly [Symbol.toStringTag]?: `@qubit-rs/client/sizes:${S}` };

export type { Query } from "./query";
export type { Mutation } from "./mutation";
export type {
  Subscription,
  StreamHandler,
  StreamUnsubscribe,
} from "./subscription";
