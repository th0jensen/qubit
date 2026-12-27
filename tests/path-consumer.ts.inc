
import { build_client, http, plain_http } from "../packages/client/dist/index.js";
declare const process: { argv: string[] };
const plugins = { lookup: (path: string[]) => path.join("/") };
for (const transport of [http(`${process.argv[2]}/rpc`), plain_http(`${process.argv[2]}/plain`)]) {
    const api = build_client<QubitServer, typeof plugins>(transport, plugins);
    const omitted = await api.entry.mutate({ secret: "key", items: [] });
    const populated = await api.entry.mutate({ secret: "key", note: "ok", items: [7] });
    const items: number[] | undefined = populated.items;
    if (Object.keys(omitted).length || "secret" in populated || populated.note !== "ok" || items?.[0] !== 7)
        throw new Error("wrong entry reply");
    if (false) {
        // @ts-expect-error An empty list is omitted from replies.
        omitted.items.length;
        // @ts-expect-error Only the request contains the secret.
        populated.secret;
        // @ts-expect-error An optional reply field is still required on input.
        await api.entry.mutate({ secret: "key" });
        // @ts-expect-error A write requires a secret.
        await api.entry.mutate({ items: [] });
    }
    const empty = await api.flags.mutate({});
    const flags = await api.flags.mutate({ true: "on" });
    if (Object.keys(empty).length || flags.true?.toUpperCase() !== "ON" || flags.false !== undefined)
        throw new Error("wrong sparse flag entries");
    if (false) {
        // @ts-expect-error Even without noUncheckedIndexedAccess, the key may be absent.
        flags.false.toUpperCase();
    }
    const catalog = api.catalog;
    const archived: string = await api.archive.query.query.query();
    if (archived !== "query handler") throw new Error("wrong sibling namespace");
    const { constructor, query, lookup, mutate } = catalog;
    const read = query.query;
    const save = mutate.subscribe.set_type.mutate.bind(null);
    const results: string[] = await Promise.all([read(), constructor.query(), save(7, "book"), read.call(null)]);
    if (results.join(",") !== "query handler,constructor handler,book:7,query handler") throw new Error(String(results));
    const [page, found] = await lookup.query({ item: "plugin collision" });
    if (!found || page?.item !== "plugin collision") throw new Error("wrong lookup handler");
    if (lookup.lookup() !== "catalog/lookup" || query.lookup.apply(null, []) !== "catalog/query") throw new Error("wrong plugin path");
}
