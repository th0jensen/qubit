import { multi, ws, with_signal } from "../packages/client/dist/index.js";

const origin = process.argv[2];
const maxSize = BigInt(process.argv[3]);
const large = 9007199254740993n;
const names = { "18446744073709551615": "exact" };
const positions = { 9007199254740991: 1, "9007199254740992": 2, "9007199254740993": 3 };
const plain = build_client<QubitServer>(plain_http(`${origin}/plain`));
const { raw } = await plain.raw_reply.query(large);
if (!raw || typeof raw !== "object" || !("values" in raw) || !Array.isArray(raw.values))
    throw new Error("missing nested raw JSON");
const expectedRaw = [large, -large, Number.MAX_SAFE_INTEGER, 1.25, 1e20, "i7"];
for (const [index, expected] of expectedRaw.entries()) {
    if (raw.values[index] !== expected) throw new Error(`raw JSON: expected ${expected}, got ${raw.values[index]}`);
}
for (const id of [7n, large, 18446744073709551615n]) {
    const ids = { 'a"b': id, 'path\\key': id - 1n, '[a\\"b]': id - 2n, "user's\"id": id - 3n };
    const echoed = await plain.escaped_ids.mutate(ids);
    const quoted: bigint = echoed['a"b'];
    if (quoted !== id || echoed['path\\key'] !== id - 1n || echoed['[a\\"b]'] !== id - 2n || echoed["user's\"id"] !== id - 3n)
        throw new Error("escaped property lost its key or bigint value");
}
const checkNumbers = async (client: typeof plain | ReturnType<typeof build_client<QubitServer>>) => {
    for (const count of [16777217, 1e50]) {
        await client.order.mutate({ price: 7, count }).then(
            () => { throw new Error("lossy overridden float"); },
            error => { if (error.code !== -32602) throw error; },
        );
    }
    const order = await client.order.mutate({ price: 7, count: 16777218 });
    if (typeof order === "string" || order.count + 1 !== 16777219) throw new Error("wrong overridden float");
    const rounded = Object(Number("9007199254740993"));
    for (const call of [
        () => client.save_wide.mutate(rounded),
        () => client.save_id.mutate(rounded),
        () => client.batch.mutate({ index: rounded, amount: 1 }),
    ]) {
        await call().then(
            () => { throw new Error("rounded boxed integer reached mutation"); },
            error => { if (error.code !== -32602) throw error; },
        );
    }
    if (BigInt(await client.save_id.mutate(Object(7))) !== 7n || await client.save_id.mutate(large) !== large)
        throw new Error("wrong boxed or exact integer");
    if (await client.save_wide.mutate(large) !== large) throw new Error("wrong u128 integer");
};
for (const transport of [http(`${origin}/rpc`), ws(`${origin}/rpc`), multi(`${origin}/rpc`)]) {
    const rpc = build_client<QubitServer>(transport);
    await checkNumbers(rpc);
    const position = await rpc.position.query({ price: 7, count: maxSize >= large ? large : 9 });
    // @ts-expect-error A number override does not make a usize safe for arithmetic.
    if (false) position.count + 1;
    if ((await rpc.position.query(position)).count !== (maxSize >= large ? large : 9))
        throw new Error("wrong overridden offset");
    const [point, others] = await rpc.points.mutate({ x: 3, y: 7 }, { item: [{ x: 9, y: 11 }] });
    const sum: number = point.x + others.item[0].y;
    if (sum !== 14) throw new Error("wrong point widths");
    if (false) {
        // @ts-expect-error Repeated u32 fields cannot accept bigint.
        await rpc.points.mutate({ x: 3n, y: 7 }, others);
        // @ts-expect-error Nesting does not widen u32 fields.
        await rpc.points.mutate(point, { item: [{ x: 1, y: 11n }] });
    }
    const saved: number | bigint = await rpc.save_id.mutate(7n);
    if (saved !== 7) throw new Error("wrong scalar reply");
    const metrics = await rpc.metrics.mutate({ count: 7n, extra: large });
    if (metrics.count !== 7 || metrics.extra !== large) throw new Error("wrong flattened metrics");
    const omitted = await rpc.memo.mutate({ other: null });
    const present = await rpc.memo.mutate({ note: "ok", other: null });
    const note: string | undefined = present.note;
    if ("note" in omitted || omitted.other !== null || note !== "ok") throw new Error("wrong memo shape");
    if (false) {
        // @ts-expect-error A transparent value has no object wrapper.
        await rpc.save_id.mutate({ inner: 7n });
        // @ts-expect-error A skipped field can be absent.
        omitted.note.toUpperCase();
        // @ts-expect-error Ordinary nullable fields remain required.
        await rpc.memo.mutate({});
    }
    const ledger = await rpc.ledger.query(names);
    if (maxSize >= large) {
        const entries = await rpc.positions.query(positions);
        // @ts-expect-error Only integer strings are valid alongside numeric indices.
        entries["not-an-integer"];
        if (entries[Number.MAX_SAFE_INTEGER] !== 1 || entries["9007199254740992"] !== 2 || entries["9007199254740993"] !== 3)
            throw new Error("rounded usize key");
        if (ledger.offsets[0][-7] !== 7 || ledger.offsets[0]["-9223372036854775807"] !== 18446744073709551615n)
            throw new Error("rounded isize key");
    }
    if (ledger.index["340282366920938463463374607431768211455"] !== 18446744073709551615n)
        throw new Error("wrong generic map key");
    if (ledger["{ [key in bigint]: bigint }"] !== "exact" || ledger.rows[0]["-9223372036854775808"] !== 18446744073709551615n)
        throw new Error("wrong map key or value");
    const small = await rpc.wide.query();
    const size = await rpc.size.query(0);
    const echoedSize = await rpc.echo_size.mutate(size);
    const row = await rpc.batch.mutate({ index: size, amount: 1.25 });
    if (row !== `${maxSize}:1.25`) throw new Error("rounded batch index");
    await rpc.batch.mutate({ index: 7, amount: large }).then(
        () => { throw new Error("rounded batch amount"); },
        error => { if (error.code !== -32602) throw error; },
    );
    const count: number = await rpc.narrow.mutate(7, echoedSize, 1.25);
    if (count !== 7 || echoedSize !== size) throw new Error("wrong size echo");
    for (const n of [16777217, 1e50]) {
        await rpc.reading.mutate({ kind: "V", id: 7, n, off: null }).then(
            () => { throw new Error("lossy optional float"); },
            error => { if (error.code !== -32602) throw error; },
        );
        await rpc.replay_choice.mutate({ id: 7, n, offset: 9 }).then(
            () => { throw new Error("lossy inline float"); },
            error => { if (error.code !== -32602) throw error; },
        );
    }
    const expected = maxSize >= large ? large : 9;
    const reading = await rpc.reading.mutate({ kind: "V", id: 7, n: 16777218, off: expected });
    // @ts-expect-error Even after removing null, the offset can be bigint.
    if (false) reading.off! + 1;
    const echoedReading = await rpc.reading.mutate(reading);
    if (reading.off !== expected || echoedReading.off !== expected || echoedReading.n !== 16777218)
        throw new Error("wrong optional replay");
    const samples = await rpc.samples.query({ kind: "V", id: 7, n: [null, 3], off: [expected] });
    // @ts-expect-error Nested offsets also require narrowing.
    if (false) samples.off![0]! + 1;
    if ((await rpc.samples.query(samples)).off?.[0] !== expected) throw new Error("wrong nested replay");
    if (maxSize >= large) {
        const choice = await rpc.replay_choice.mutate({ id: 7, n: 16777218, offset: large });
        if (typeof choice === "string") throw new Error("wrong variant");
        const { offset } = choice;
        // @ts-expect-error An aliased usize needs narrowing before arithmetic.
        if (false) offset + 1;
        if (offset !== large) throw new Error("wrong inline offset");
        const replay = await rpc.replay_choice.mutate(choice);
        if (typeof replay === "string" || replay.offset !== large || replay.n !== 16777218)
            throw new Error("rounded inline alias");
        const n = await rpc.echo_size.mutate(large, with_signal(new AbortController().signal));
        const offsets = await rpc.offsets.query(-large, { item: [[n, -large]] });
        const again = await rpc.offsets.query(offsets.item[0][1], offsets);
        if (again.item[0][0] !== large || again.item[0][1] !== -large) throw new Error("rounded nested sizes");
    }
    const { total } = await rpc.counts.query({ small: 7, total: maxSize });
    if (BigInt(total) !== maxSize) throw new Error("wrong inline size");
    const page = await rpc.round_trip.mutate({ item: [7n, -large] }, with_signal(new AbortController().signal));
    if (false) {
        // @ts-expect-error A usize result does not widen a u32 argument.
        await rpc.size.query(0n);
        // @ts-expect-error A size in the next argument does not widen a u32.
        await rpc.narrow.mutate(7n, size, 1.25);
        // @ts-expect-error A size does not widen a floating-point parameter.
        await rpc.narrow.mutate(7, size, 1n);
        // @ts-expect-error Wide keys use integer strings, not rounded JS numbers.
        ledger.rows[0][9007199254740992];
        // @ts-expect-error An inline usize can exceed the safe range even beside a u32.
        total + 1;
        // @ts-expect-error Small wide values arrive as numbers.
        small + 1n;
        // @ts-expect-error A pointer-sized result can exceed Number.MAX_SAFE_INTEGER.
        size + 1;
        // @ts-expect-error Cancellation must not bypass the nested output contract.
        page.item[0] + 1n;
        // @ts-expect-error Integer inputs do not accept arbitrary strings.
        await rpc.echo.query("7");
    }
    const counts: number[] = await rpc.numbers.query();
    if (counts[1] !== 7 || small !== 7 || BigInt(size) !== maxSize || page.item[0] !== 7 || page.item[1] !== -large)
        throw new Error("wrong numeric result");
    if (await rpc.echo.query(7n) !== 7 || await rpc.echo.query(large) !== large || await rpc.echo.query(7) !== 7)
        throw new Error("wrong bigint echo");
    if ("subscribe" in transport) {
        const items: (number | bigint)[][] = [];
        await new Promise<void>((resolve, reject) => rpc.watch.subscribe(size, large, {
            on_data: row => {
                if (false) {
                    // @ts-expect-error Streamed sizes also need narrowing.
                    row.item[0] + 1;
                    // @ts-expect-error Streamed wide values can be small.
                    row.item[1] + 1n;
                }
                items.push(row.item);
            },
            on_error: reject, on_end: resolve,
        }));
        if (items.length !== 1 || BigInt(items[0][0]) !== maxSize || items[0][1] !== large) throw new Error("wrong stream");
        transport.close();
    }
}
await checkNumbers(plain);
const position = await plain.position.query({ price: 7, count: 9 });
if (position.count + 1 !== 10) throw new Error("wrong tagged offset");
for (const n of [16777217, 1e50]) {
    await plain.reading.mutate({ kind: "V", id: 7, n, off: null }).then(
        () => { throw new Error("lossy tagged optional float"); },
        error => { if (error.code !== -32602) throw error; },
    );
}
const reading = await plain.reading.mutate({ kind: "V", id: 7, n: null, off: 9 });
if (reading.n !== null || reading.off! + 1 !== 10) throw new Error("wrong tagged reading");
if (false) {
    // @ts-expect-error Tagged optional offsets cannot accept bigint.
    await plain.reading.mutate({ kind: "V", id: 7, n: null, off: large });
}
const local = await plain.replay_choice.mutate({ id: 7, n: 3, offset: 9 });
if (typeof local === "string" || local.offset + 1 !== 10) throw new Error("wrong tagged alias");
if (false) {
    // @ts-expect-error Tagged offsets stay numbers through aliases.
    await plain.replay_choice.mutate({ id: 7, n: 3, offset: large });
}
const wrapped: Wrapper<bigint> = 7n;
const saved: bigint = await plain.save_id.mutate(wrapped);
if (saved !== 7n) throw new Error("wrong tagged scalar reply");
const metrics = await plain.metrics.mutate({ count: 7n, extra: large });
if (metrics.count !== 7n || metrics.extra !== large) throw new Error("wrong tagged metrics");
if ("note" in await plain.memo.mutate({ other: null }) ||
    (await plain.memo.mutate({ note: "ok", other: null })).note !== "ok") throw new Error("wrong tagged memo shape");
if (maxSize >= large) {
    const entry: number = (await plain.positions.query(positions))["9007199254740993"];
    if (entry !== 3) throw new Error("wrong plain usize key");
}
const balance: bigint = (await plain.ledger.query(names)).rows[0]["-9223372036854775808"];
if (balance !== 18446744073709551615n) throw new Error("wrong plain map value");
const exact: bigint = (await plain.wide.query()) + 1n;
const echoed: bigint = await plain.echo.query(large);
const nested: bigint[] = (await plain.round_trip.mutate({ item: [7n, -large] })).item;
if (exact !== 8n || echoed !== large || nested[0] !== 7n || nested[1] !== -large) throw new Error("wrong plain result");
if (false) {
    const count: number = (await plain.size.query(0)) + 1;
    void count;
    // @ts-expect-error Tagged pointer-sized arguments must remain numbers.
    await plain.echo_size.mutate(large);
    // @ts-expect-error Nested pointer-sized arguments stay numbers too.
    await plain.offsets.query(1, { item: [[large, 1]] });
    // @ts-expect-error Tagged wide arguments retain their bigint contract.
    await plain.echo.query(7);
}
