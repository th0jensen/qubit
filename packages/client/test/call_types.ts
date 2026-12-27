import { http, type Mutation, type Query, build_client, multi, with_signal } from "../src";

type Server = { search: Query<[filter: { signal: string }], number[]>; save: Mutation<[], boolean> };
const { search, save } = build_client<Server>(http("/rpc"));
declare const signal: AbortSignal;

const mockQuery: Query<[name: string], number> = { query: async (...args) => args[0].length };
const mockMutation: Mutation<[name: string], number> = { mutate: async (name) => name.length };
mockQuery.query("Ada") satisfies Promise<number>;
mockMutation.mutate("Ada") satisfies Promise<number>;

export function mock<A extends unknown[], R>(fn: (...args: A) => Promise<R>): Query<A, R> & Mutation<A, R> {
  return { query: fn, mutate: fn };
}

const plugins = { key: (path: string[]) => path.join(".") };
const extended = build_client<Server, typeof plugins>(http("/rpc"), plugins);
extended.search.key() satisfies string;
extended.search.query({ signal: "green" }, with_signal(signal)) satisfies Promise<number[]>;

const mutatePlugin = { mutate: () => "plugin key" };
// @ts-expect-error: a plugin cannot change the apparent return type of a real write
build_client<Server, typeof mutatePlugin>(http("/rpc"), mutatePlugin);
// @ts-expect-error: reserved keys are rejected even with inferred plugins
build_client(http("/rpc"), { query: () => "plugin key" });
// @ts-expect-error: the subscription operation is also reserved
build_client(http("/rpc"), { ...plugins, subscribe: () => "plugin key" });

// @ts-expect-error: plugins cannot replace native methods on callable operations
build_client(http("/rpc"), { bind: () => "plugin key" });
// @ts-expect-error: call is reserved at construction too
build_client(http("/rpc"), { call: () => "plugin key" });
// @ts-expect-error: apply is reserved at construction too
build_client(http("/rpc"), { apply: () => "plugin key" });
extended.save.mutate.bind(null)() satisfies Promise<boolean>;

declare const thenPlugin: { then: () => string };
// @ts-expect-error: a then plugin would make namespaces thenable
build_client(http("/rpc"), thenPlugin);
const { catalog } = build_client<{ catalog: { then: Mutation<[], boolean> } }>(http("/rpc"));
Promise.resolve(catalog) satisfies Promise<typeof catalog>;
catalog.then.mutate() satisfies Promise<boolean>;

declare const dynamic: Record<string, () => string>;
const dynamicClient = build_client<Server, typeof dynamic>(http("/rpc"), dynamic);
dynamicClient.save.mutate() satisfies Promise<boolean>;
// @ts-expect-error: even a widened plugin dictionary cannot type a write as a local string
dynamicClient.save.mutate() satisfies string;
// @ts-expect-error: a dynamic plugin dictionary cannot add a mutation to a query
dynamicClient.search.mutate();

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
