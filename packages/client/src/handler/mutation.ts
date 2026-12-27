import type { SizeHint } from ".";

export type Mutation<Args extends any[], Return, Sizes extends boolean = false> = SizeHint<Sizes> & {
  mutate: (...args: Args) => Promise<Return>;
};
