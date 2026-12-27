import type { SizeHint } from ".";

export type Query<Args extends any[], Return, Sizes extends boolean = false> = SizeHint<Sizes> & {
  query: (...args: Args) => Promise<Return>;
};
