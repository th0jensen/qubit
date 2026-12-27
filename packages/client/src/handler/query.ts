import type { SizeHint } from ".";

export type Query<
  Args extends any[],
  Return,
  Sizes extends boolean = false,
  SizeArgs extends number = never,
> = SizeHint<Sizes, SizeArgs> & {
  query: (...args: Args) => Promise<Return>;
};
