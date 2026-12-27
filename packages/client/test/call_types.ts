import { type Mutation, type Query, type Subscription, type Transport, build_client, with_signal } from "../src";

type Server = {
  stats: { read: Query<[], number>; save: Mutation<[string], boolean>; watch: Subscription<[], null> };
};

declare const transport: Transport;
const api = build_client<Server>(transport);
const option = with_signal(new AbortController().signal);
api.stats.read.query();
api.stats.read.query(option);
api.stats.save.mutate("value", option);
// @ts-expect-error The signal cannot replace a required argument.
api.stats.save.mutate(option);
// @ts-expect-error Ordinary JSON objects are RPC arguments, not call options.
api.stats.read.query({ signal: option.signal });
// @ts-expect-error Subscriptions use the returned stop function.
api.stats.watch.subscribe(() => {}, option);
