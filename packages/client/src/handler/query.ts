import type { CallArgs } from "../call_options";

export type Query<Args extends any[], Return> = {
  query: (...args: CallArgs<Args>) => Promise<Return>;
};
