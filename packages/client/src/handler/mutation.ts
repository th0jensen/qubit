import type { RpcCall } from "../call_options";

export type Mutation<Args extends any[], Return> = {
  mutate: RpcCall<Args, Return>;
};
