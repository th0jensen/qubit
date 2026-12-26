import type { RpcCall } from "../call_options";

export type Query<Args extends any[], Return> = {
  query: RpcCall<Args, Return>;
};
