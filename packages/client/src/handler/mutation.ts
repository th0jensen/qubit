import type { SizeHint } from ".";

export type Mutation<
  Args extends any[],
  Return,
  Sizes extends boolean = false,
  SizeArgs extends number = never,
> = SizeHint<Sizes, SizeArgs> & {
  mutate: (...args: Args) => Promise<Return>;
};
