import type { CallArgs } from "../call_options";

export type Mutation<Args extends any[], Return> = {
  mutate: (...args: CallArgs<Args>) => Promise<Return>;
};
