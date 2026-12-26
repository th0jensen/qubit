import { http, type Mutation, type Query, multi, with_signal } from "../src";

declare const search: Query<[filter: { signal: string }], number[]>;
declare const save: Mutation<[], boolean>;
declare const signal: AbortSignal;

const mockQuery: Query<[name: string], number> = { query: async (name) => name.length };
const mockMutation: Mutation<[name: string], number> = { mutate: async (name) => name.length };
mockQuery.query("Ada", with_signal(signal)) satisfies Promise<number>;
mockMutation.mutate("Ada") satisfies Promise<number>;

const payload = { jsonrpc: "2.0" as const, id: 1, method: "ping", params: [] };
http("/rpc").query(1, payload);
multi("/rpc").mutate(1, payload);

search.query({ signal: "green" }) satisfies Promise<number[]>;
search.query({ signal: "green" }, with_signal(signal)) satisfies Promise<number[]>;
save.mutate(with_signal(signal)) satisfies Promise<boolean>;
// @ts-expect-error: the option cannot replace a required procedure argument
search.query(with_signal(signal));
// @ts-expect-error: an untagged object is not a call option
save.mutate({ signal });
// @ts-expect-error: only AbortSignal is accepted
with_signal("abort");
