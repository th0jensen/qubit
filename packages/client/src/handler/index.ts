// A well-known symbol keeps the type-only hint shared across ESM and CommonJS declarations.
export type SizeHint<Result extends boolean, Args extends number = never> = {
  readonly [Symbol.toStringTag]?: [result: Result, argumentIndices: Args];
};

export type { Query } from "./query";
export type { Mutation } from "./mutation";
export type {
  Subscription,
  StreamHandler,
  StreamUnsubscribe,
} from "./subscription";
