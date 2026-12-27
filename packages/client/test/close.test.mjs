import assert from 'node:assert/strict';
import { getEventListeners } from 'node:events';
import test from 'node:test';
import { runInNewContext } from 'node:vm';
import commonjs from '../dist/index.cjs';
import { build_client, http, multi, plain_http, with_signal, ws } from '../dist/index.js';

function sockets(t) {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const instances = [];
  class WebSocket extends EventTarget {
    sent = [];
    closes = 0;
    constructor() { super(); instances.push(this); }
    send(data) { this.sent.push(JSON.parse(data)); }
    close() { this.closes++; this.dispatchEvent(new Event('close')); }
    message(fields) {
      this.dispatchEvent(new MessageEvent('message', { data: JSON.stringify({ jsonrpc: '2.0', ...fields }) }));
    }
  }
  return { WebSocket, instances };
}

for (const factory of [http, ws]) {
  test(`${factory.name}: correlate original numeric IDs and reject fractional error codes`, async t => {
    const fixture = sockets(t);
    const result = '"result":{"id":1e-400,"code":1.25,"large":9007199254740993,"near":1.00000000000000001}';
    const rpcError = code => `"error":{"code":${code},"message":"peer","data":1e-400}`;
    for (const [id, field, expected] of [
      ['0', result, 'data'], ['0e-20', result, 'data'], ['1e-400', result, 'invalid'],
      ['-1e-400', rpcError('-32603'), 'invalid'], ['0', rpcError('-32603'), 'error'],
      ['0', rpcError('1.25'), 'invalid'], ['0', rpcError('-32603.000000000000000001'), 'invalid'],
    ]) {
      const raw = `{"jsonrpc":"2.0","id":${id},${field}}`;
      const transport = factory('/rpc', { ...fixture, fetch: async () => new Response(raw) });
      const peer = fixture.instances.at(-1);
      if (peer) peer.dispatchEvent(new Event('open'));
      const api = build_client(transport);
      const call = factory === ws ? api.save.mutate() : api.read.query();
      if (peer) peer.dispatchEvent(new MessageEvent('message', { data: raw }));
      if (expected === 'data') assert.deepEqual(await call, { id: 0, code: 1.25, large: 9007199254740993n, near: 1 });
      else if (expected === 'error') await assert.rejects(call, { code: -32603, message: 'peer', data: 0 });
      else await assert.rejects(call, /malformed.*response/i);
      transport.close?.();
    }
  });
}

test('rounded subscription IDs cannot open, deliver to, or close stream zero', async t => {
  const fixture = sockets(t), transport = ws('/rpc', fixture), api = build_client(transport);
  t.after(() => transport.close());
  const [peer] = fixture.instances;
  peer.dispatchEvent(new Event('open'));
  const send = fields => peer.dispatchEvent(new MessageEvent('message', { data: `{"jsonrpc":"2.0",${fields}}` }));
  const bad = new Promise(resolve => api.watch.subscribe({ on_error: resolve }));
  send('"id":0,"result":1e-400');
  assert.match((await bad).message, /invalid subscription id/i);
  const seen = [];
  api.watch.subscribe({ on_data: x => seen.push(x), on_end: () => seen.push('end') });
  send('"id":1,"result":0');
  const notify = (subscription, value, method = 'watch_notif') => send(`"method":"${method}","params":{"subscription":${subscription},"result":${value}}`);
  notify('1e-400', '"wrong"');
  notify('0', '{"close_stream":1e-400,"count":0}');
  notify('0', '{"close_stream":0,"count":0,"error":{"code":1.25,"message":"wrong"}}');
  notify('0', '{"close_stream":1e-400,"count":2.5}', 'qubit.item');
  notify('0', '{"close_stream":0,"count":1}');
  await new Promise(setImmediate);
  assert.deepEqual(seen, [{ close_stream: 0, count: 2.5 }, 'end']);
});

for (const factory of [http, plain_http, ws, multi]) {
  test(`${factory.name}: preserve toJSON and validate numbers after serialization`, async t => {
    const fixture = sockets(t);
    const sent = [];
    const fetch = async (url, init) => {
      const params = new URL(url).searchParams;
      const raw = init.body ?? params.get('args') ?? decodeURIComponent(params.get('input'));
      sent.push(raw);
      if (factory === plain_http) return Response.json(true, { headers: { 'Content-Type': init.headers.accept } });
      return Response.json({ jsonrpc: '2.0', id: JSON.parse(raw).id, result: true });
    };
    const transport = factory('http://example.test', { fetch, ...fixture, http: { fetch }, ws: fixture });
    t.after(() => transport.close?.());
    const api = build_client(transport);
    const [peer] = fixture.instances;
    if (peer) {
      peer.send = raw => {
        sent.push(raw);
        peer.message({ id: JSON.parse(raw).id, result: true });
      };
      peer.dispatchEvent(new Event('open'));
    }
    const { signal } = new AbortController();
    const error = { name: 'TypeError', message: /finite/ };
    for (const value of [NaN, Infinity, -Infinity]) {
      await assert.rejects(api.save.mutate(value, with_signal(signal)), error);
      await assert.rejects(api.save.mutate({ rows: [{ value }] }), error);
      await assert.rejects(api.read.query([value]), error);
      await assert.rejects(api.save.mutate(Object(value)), error);
      await assert.rejects(api.save.mutate({ rows: [{ value: Object(value) }] }), error);
    }
    await assert.rejects(api.save.mutate({ toJSON: () => NaN }), error);
    if (peer) {
      const failure = await new Promise(resolve => api.watch.subscribe({ value: Infinity }, { on_error: resolve }));
      assert.match(failure.message, /finite/);
    }
    assert.deepEqual(sent, []);
    assert.equal(getEventListeners(signal, 'abort').length, 0);
    assert.equal(await api.save.mutate(null), true);
    assert.equal(await api.read.query([7, -1.25, 9007199254740993n]), true);
    assert.equal(sent.length, 2);
    assert.match(sent[0], /\[null\]/);
    assert.match(sent[1], /\[7,-1\.25,9007199254740993\]/);
    const rounded = Number('9007199254740993');
    await api.save.mutate(Object(rounded), { rows: [Object(-rounded), Object(7), Object(-1.25), 9007199254740993n] });
    assert.ok(sent[2].includes('[9.007199254740992e+15,{"rows":[-9.007199254740992e+15,7,-1.25,9007199254740993]}]'));

    const keys = [];
    const rows = Object.assign([1], { toJSON(key) { keys.push(key); return [2]; } });
    await api.save.mutate({ nested: { toJSON(key) { keys.push(key); return 9007199254740993n; } }, rows });
    assert.deepEqual(keys, ['nested', 'rows']);
    assert.ok(sent[3].includes('[{"nested":9007199254740993,"rows":[2]}]'));
    await api.save.mutate({ toJSON: key => ({ key, toJSON: () => 'called twice' }) });
    assert.ok(sent[4].includes('[{"key":"0"}]'));
    await assert.rejects(api.save.mutate(Object.assign([1], { toJSON: () => [Infinity] })), error);
    assert.equal(sent.length, 5);

    const native = JSON.rawJSON;
    try {
      JSON.rawJSON = undefined;
      const text = '0,"0",\\0';
      await api.save.mutate([0, text, { toJSON: key => BigInt(key) + 9007199254740993n }, -0, 0.01, rounded]);
      assert.ok(sent[5].includes(`[0,${JSON.stringify(text)},9007199254740995,0,0.01,9.007199254740992e+15]`));

      const foreign = runInNewContext(`({
        rows: [Object(0), 9007199254740993n, Object(9007199254740992), Object(-9007199254740993n)],
        custom: Object.assign(Object(Infinity), { toJSON(key) { return key; } }),
        invalid: Object(Infinity),
      })`);
      for (const raw of [native, undefined]) {
        JSON.rawJSON = raw;
        const before = sent.length;
        await assert.rejects(api.save.mutate({ toJSON: () => foreign.invalid }), error);
        assert.equal(sent.length, before);
        await api.save.mutate({ rows: foreign.rows, custom: foreign.custom });
        assert.ok(sent[before].includes('{"rows":[0,9007199254740993,9.007199254740992e+15,-9007199254740993],"custom":"custom"}'));
      }
    } finally {
      JSON.rawJSON = native;
    }
  });
}

for (const phase of ['connecting', 'open', 'backoff']) {
  test(`ws.close while ${phase} rejects outstanding work and never reconnects`, async (t) => {
    const fixture = sockets(t);
    const transport = ws('ws://example.test', fixture);
    const api = build_client(transport);
    const [peer] = fixture.instances;
    if (phase !== 'connecting') peer.dispatchEvent(new Event('open'));
    const query = api.lookup.query();
    if (phase === 'backoff') peer.dispatchEvent(new Event('close'));
    const mutation = api.save.mutate();
    const errors = [];
    const unsubscribe = api.events.subscribe({ on_error: e => errors.push(e) });

    transport.close();
    transport.close();
    peer.dispatchEvent(new Event('open'));
    peer.message({ id: 0, result: 'late' });
    t.mock.timers.tick(60_000);

    await assert.rejects(query, phase === 'backoff' ? /disconnected/i : /closed/i);
    await Promise.all([mutation, api.lookup.query()].map(p => assert.rejects(p, /closed/i)));
    assert.equal(errors.length, 1);
    assert.match(errors[0].message, /closed/i);
    unsubscribe(); // Stopping after the close error must not terminate twice.
    assert.throws(() => transport.subscribe('id', () => {}), /closed/i);
    assert.equal(peer.sent.length, { connecting: 0, open: 3, backoff: 1 }[phase]);
    assert.equal(peer.closes, phase === 'backoff' ? 0 : 1);
    assert.equal(fixture.instances.length, 1);
  });
}

for (const registered of [false, true]) {
  test(`disconnect owns the terminal callback before a same-turn stop (registered: ${registered})`, async t => {
    const fixture = sockets(t), transport = ws('ws://example.test', fixture);
    t.after(() => transport.close());
    const [peer] = fixture.instances, events = [];
    let removals = 0;
    const api = build_client({ ...transport, subscribe(...args) {
      const remove = transport.subscribe(...args);
      return () => { removals++; remove(); };
    } });
    peer.dispatchEvent(new Event('open'));
    const stop = api.watch.subscribe({ on_end: () => events.push('end'), on_error: e => events.push(e) });
    peer.message({ id: peer.sent[0].id, result: 7 });
    if (registered) await new Promise(setImmediate);
    peer.dispatchEvent(new Event('close'));
    stop(); stop();
    assert.deepEqual(events, []);
    await new Promise(setImmediate);
    stop();
    assert.equal(events.length, 1);
    assert.match(events[0].message, /disconnected/i);
    assert.equal(removals, Number(registered));
    t.mock.timers.tick(500);
    fixture.instances[1].dispatchEvent(new Event('open'));
    assert.deepEqual(fixture.instances[1].sent, []);
  });
}

test('an unexpected disconnect reconnects and serves queued requests', async (t) => {
  const fixture = sockets(t);
  const transport = ws('ws://example.test', fixture);
  const [first] = fixture.instances;
  const api = build_client(transport);
  first.dispatchEvent(new Event('open'));
  const lost = assert.rejects(api.save.mutate(123), /disconnected/i);
  first.dispatchEvent(new Event('close'));
  const reply = api.lookup.query(42);
  // This connection attempt also fails, before the queued call can be sent.
  t.mock.timers.tick(500);
  fixture.instances[1].dispatchEvent(new Event('close'));
  t.mock.timers.tick(1000);
  const second = fixture.instances[2];
  second.dispatchEvent(new Event('open'));
  assert.deepEqual(second.sent, [{ jsonrpc: '2.0', id: 1, method: 'lookup', params: [42] }]);
  first.message({ id: 1, result: 'stale' });
  second.message({ id: 1, result: 'fresh' });
  assert.equal(await reply, 'fresh');
  transport.close();
  await lost;
});

for (const queued of [true, false]) {
  test(`synchronous send failure ${queued ? 'draining the queue' : 'on an open socket'} settles calls without replay`, async t => {
    const fixture = sockets(t);
    const transport = ws('ws://example.test', fixture);
    t.after(() => transport.close());
    const api = build_client(transport), [first] = fixture.instances;
    const { signal } = new AbortController();
    const failure = new Error('write failed');
    const rejectsSend = p => assert.rejects(p, e => /disconnected/i.test(e.message) && e.cause === failure);
    let pending;
    if (!queued) {
      first.dispatchEvent(new Event('open'));
      pending = rejectsSend(api.pending.query(with_signal(signal)));
    }
    first.send = raw => { first.sent.push(JSON.parse(raw)); throw failure; };
    const save = rejectsSend(api.save.mutate(with_signal(signal)));
    const fresh = api.fresh.query(with_signal(signal));
    if (queued) first.dispatchEvent(new Event('open'));
    assert.equal(first.closes, 1);
    await Promise.all([pending, save]);
    assert.equal(getEventListeners(signal, 'abort').length, 1);
    t.mock.timers.tick(500);
    const second = fixture.instances[1];
    second.dispatchEvent(new Event('open'));
    assert.deepEqual(first.sent.map(p => p.method), queued ? ['save'] : ['pending', 'save']);
    assert.deepEqual(second.sent.map(p => p.method), ['fresh']);
    const { id } = second.sent[0];
    first.message({ id, result: 'stale' });
    second.message({ id, result: 'recovered' });
    assert.equal(await fresh, 'recovered');
    assert.equal(getEventListeners(signal, 'abort').length, 0);
  });
}

test('cancellation churn cannot misdirect late replies', async t => {
  const fixture = sockets(t), transport = ws('ws://example.test', fixture);
  t.after(() => transport.close());
  const api = build_client(transport), [peer] = fixture.instances;
  peer.dispatchEvent(new Event('open'));
  let live, liveId;
  const dropped = [];
  for (let i = 0; i < 1000; i++) {
    const controller = new AbortController();
    const rejected = assert.rejects(api.slow.query(with_signal(controller.signal)), { name: 'AbortError' });
    dropped.push(peer.sent.at(-1).id);
    controller.abort(); await rejected;
    if (i === 2) { live = api.save.mutate(); liveId = peer.sent.at(-1).id; }
  }
  for (const id of dropped.reverse()) peer.message({ id, error: { code: -32000, message: 'late' } });
  peer.message({ id: liveId, result: 'saved' });
  assert.equal(await live, 'saved');
  assert.equal(peer.closes, 0);
  const invalid = assert.rejects(api.read.query(), /cannot correlate/);
  peer.message({ id: peer.sent.at(-1).id + 1, result: true });
  await invalid;
  t.mock.timers.tick(500);
  const replacement = fixture.instances[1];
  replacement.dispatchEvent(new Event('open'));
  const stale = assert.rejects(api.read.query(), /cannot correlate/);
  replacement.message({ id: dropped.at(-1), result: 'previous socket' });
  await stale;
});

for (const count of [127, 128, 513]) {
  test(`sparse cancellations (${count}) never hide a duplicate for completed ID 1`, async t => {
    const fixture = sockets(t), transport = ws('/rpc', fixture), api = build_client(transport);
    t.after(() => transport.close());
    const [peer] = fixture.instances, dropped = [];
    peer.dispatchEvent(new Event('open'));
    for (let i = 0; i < count; i++) {
      const controller = new AbortController();
      const cancelled = assert.rejects(api.read.query(with_signal(controller.signal)), { name: 'AbortError' });
      dropped.push(peer.sent.at(-1).id);
      controller.abort(); await cancelled;
      const call = api.save.mutate();
      peer.message({ id: peer.sent.at(-1).id, result: i });
      assert.equal(await call, i);
    }
    const live = api.read.query();
    for (const id of dropped.reverse()) peer.message({ id, result: 'late' });
    peer.message({ id: peer.sent.at(-1).id, result: 'live' });
    assert.equal(await live, 'live');
    const pending = api.save.mutate(), id = peer.sent.at(-1).id;
    peer.message({ id: 1, result: 'duplicate' });
    peer.message({ id, result: 'must not resolve' });
    await assert.rejects(pending, /cannot correlate/);
    assert.equal(peer.closes, 1);
  });
}

test('a cancelled call permits only one late reply even after cancellation churn', async t => {
  const fixture = sockets(t), transport = ws('/rpc', fixture), api = build_client(transport);
  t.after(() => transport.close());
  const [peer] = fixture.instances;
  peer.dispatchEvent(new Event('open'));
  for (let i = 0; i < 160; i++) {
    const controller = new AbortController();
    const cancelled = assert.rejects(api.read.query(with_signal(controller.signal)), { name: 'AbortError' });
    controller.abort(); await cancelled;
  }
  const pending = api.save.mutate(), id = peer.sent.at(-1).id;
  peer.message({ id: 31, result: 'late' });
  assert.equal(peer.closes, 0);
  peer.message({ id: 31, result: 'duplicate' });
  peer.message({ id, result: 'must not resolve' });
  await assert.rejects(pending, /cannot correlate/);
});

test('sparse history reuses freed capacity and reconnects without replay on overflow', async t => {
  const fixture = sockets(t), transport = ws('/rpc', fixture), api = build_client(transport);
  t.after(() => transport.close());
  const [peer] = fixture.instances;
  peer.dispatchEvent(new Event('open'));
  const pending = assert.rejects(api.save.mutate(), /cancellation history is full/);
  for (let id = 1; id <= 129 * 32; id++) {
    if (id % 32 === 0 || id === 1) {
      // The late reply frees the first of 128 occupied words just before a new word is needed.
      if (id === 128 * 32) peer.message({ id: 1, result: 'late' });
      const controller = new AbortController();
      const cancelled = assert.rejects(api.read.query(with_signal(controller.signal)), { name: 'AbortError' });
      controller.abort(); await cancelled;
    } else {
      const read = api.read.query();
      peer.message({ id, result: true }); await read;
    }
    assert.equal(peer.closes, Number(id === 129 * 32));
  }
  await pending;
  const fresh = api.fresh.query();
  t.mock.timers.tick(500);
  const next = fixture.instances[1];
  next.dispatchEvent(new Event('open'));
  assert.deepEqual(next.sent.map(p => p.method), ['fresh']);
  peer.message({ id: next.sent[0].id, result: 'stale' });
  next.message({ id: next.sent[0].id, result: 'new socket' });
  assert.equal(await fresh, 'new socket');
});

for (const mode of ['reject', 'reject-after-close', 'resolve-after-close', 'stop-first']) {
  test(`concurrent async on_data callbacks settle once (${mode})`, async t => {
    const fixture = sockets(t), transport = ws('ws://example.test', fixture);
    t.after(() => transport.close());
    const [peer] = fixture.instances, events = [], callbacks = [];
    let removals = 0;
    const api = build_client({ ...transport, subscribe(...args) {
      const remove = transport.subscribe(...args);
      return () => { removals++; remove(); };
    } });
    peer.dispatchEvent(new Event('open'));
    const stop = api.watch.subscribe({
      async on_data(value) {
        const gate = Promise.withResolvers(); callbacks.push(gate);
        await gate.promise;
        if (mode !== 'resolve-after-close') throw new Error(`callback ${value}`);
      },
      on_error(error) { events.push(error.message); stop(); }, on_end() { events.push('end'); },
    });
    peer.message({ id: peer.sent[0].id, result: 7 });
    const notify = result => peer.message({ method: 'watch_notif', params: { subscription: 7, result } });
    notify(1); notify(2);
    await new Promise(setImmediate);
    if (mode.endsWith('after-close')) notify({ close_stream: 7, count: 2 });
    assert.deepEqual(events, []);
    if (mode === 'stop-first') stop();
    callbacks[1].resolve(); await new Promise(setImmediate);
    if (mode === 'resolve-after-close') assert.deepEqual(events, []);
    callbacks[0].resolve(); await new Promise(setImmediate);
    notify(3); stop(); stop();
    assert.equal(callbacks.length, 2);
    assert.deepEqual(events, [mode.startsWith('reject') ? 'callback 2' : 'end']);
    assert.equal(removals, 1);
    assert.deepEqual(peer.sent.map(p => p.method), mode.endsWith('after-close') ? ['watch'] : ['watch', 'watch_unsub']);
  });
}

for (const mode of ['complete', 'server error', 'missing item', 'missing terminal']) {
  test(`disconnect while on_data is pending: ${mode}`, async t => {
    const fixture = sockets(t), transport = ws('ws://example.test', fixture);
    t.after(() => transport.close());
    const [peer] = fixture.instances, gate = Promise.withResolvers(), events = [];
    peer.dispatchEvent(new Event('open'));
    const stop = build_client(transport).watch.subscribe({
      async on_data(x) { events.push(x); await gate.promise; },
      on_error(e) { events.push(e); }, on_end() { events.push('end'); },
    });
    peer.message({ id: peer.sent[0].id, result: 7 });
    await new Promise(setImmediate);
    const notify = (method, result) => peer.message({ method, params: { subscription: 7, result } });
    const failure = { code: -32603, message: 'Internal error' };
    const close = { close_stream: 7, count: mode === 'missing item' ? 2 : 1 };
    if (mode === 'server error') notify('watch_notif', { ...close, error: failure });
    notify('qubit.item', 'item');
    if (mode !== 'server error' && mode !== 'missing terminal') notify('watch_notif', close);
    peer.dispatchEvent(new Event('close'));
    await new Promise(setImmediate);
    const incomplete = mode.startsWith('missing');
    if (incomplete) assert.match(events[1]?.message, /disconnected/i);
    else assert.deepEqual(events, ['item']);
    gate.resolve(); await new Promise(setImmediate); stop();
    assert.equal(events.length, 2);
    if (mode === 'server error') assert.deepEqual(events[1].cause, failure);
    if (mode === 'complete') assert.equal(events[1], 'end');
    assert.deepEqual(peer.sent.map(p => p.method), ['watch']);
  });
}

test('subscription acknowledgements accept exactly the IDs a notification can carry', async t => {
  const fixture = sockets(t), transport = ws('ws://example.test', fixture);
  t.after(() => transport.close());
  const [peer] = fixture.instances, api = build_client(transport);
  peer.dispatchEvent(new Event('open'));
  for (const id of [-1, 1.5, 2 ** 53, null, false, 0, Number.MAX_SAFE_INTEGER, 'stream']) {
    const events = [], stop = api.watch.subscribe({ on_data: x => events.push(x),
      on_end: () => events.push('end'), on_error: e => events.push(e) });
    peer.message({ id: peer.sent.at(-1).id, result: id });
    await new Promise(setImmediate);
    if ([0, Number.MAX_SAFE_INTEGER, 'stream'].includes(id)) {
      peer.message({ method: 'qubit.item', params: { subscription: id, result: 'item' } });
      peer.message({ method: 'watch_notif', params: { subscription: id, result: { close_stream: id, count: 1 } } });
      assert.deepEqual(events, ['item', 'end']);
    } else {
      assert.equal(events.length, 1);
      assert.match(events[0].message, /invalid subscription id/i);
    }
    stop();
  }
  assert.ok(peer.sent.every(p => p.method === 'watch'));
});

test('a rejected subscription delivers an Error with the JSON-RPC rejection as its cause', async (t) => {
  const fixture = sockets(t);
  const transport = ws('ws://example.test', fixture);
  const [peer] = fixture.instances;
  peer.dispatchEvent(new Event('open'));
  const api = build_client(transport);
  const failed = new Promise(resolve => api.countdown.subscribe('bad', { on_error: resolve }));
  const rejection = { code: -32602, message: 'Invalid params', data: 'trailing characters at line 1 column 2' };
  peer.message({ id: peer.sent[0].id, error: rejection });
  const error = await failed;
  assert.ok(error instanceof Error);
  assert.equal(error.message, rejection.message);
  assert.deepEqual(error.cause, rejection);
  transport.close();
});

test('closing inside a subscriber stops buffered and later notifications', async (t) => {
  const fixture = sockets(t);
  const transport = ws('ws://example.test', fixture);
  const [peer] = fixture.instances;
  peer.dispatchEvent(new Event('open'));
  const seen = [];
  build_client(transport).watch.subscribe(value => { seen.push(value); transport.close(); });
  peer.message({ id: peer.sent[0].id, result: 'stream' });
  const notify = result => peer.message({ method: 'watch_notif', params: { subscription: 'stream', result } });
  notify(1);
  notify(2);
  await new Promise(setImmediate);
  notify(3);
  assert.deepEqual(seen, [1]);
});

for (const [name, wrap] of Object.entries({
  original: transport => transport,
  spread: transport => ({ ...transport }),
  delegate: transport => ({ query: (...args) => transport.query(...args), mutate: (...args) => transport.mutate(...args) }),
  proxy: transport => new Proxy(transport, {}),
})) {
  test(`${name}: a second client ignores the canceled client’s late reply`, async (t) => {
    const fixture = sockets(t);
    const transport = ws('ws://example.test', fixture);
    const [peer] = fixture.instances;
    peer.dispatchEvent(new Event('open'));
    const controller = new AbortController();
    const first = build_client(transport).slow.query(123, with_signal(controller.signal));
    controller.abort();
    await assert.rejects(first, { name: 'AbortError' });
    const second = commonjs.build_client(wrap(transport)).slow.query(456);
    for (const { id, params } of peer.sent) peer.message({ id, result: params[0] });
    assert.equal(await second, 456);
    transport.close();
  });

  test(`${name}: aborting before open preserves the other client’s queued mutation`, async (t) => {
    const fixture = sockets(t);
    const transport = ws('ws://example.test', fixture);
    const [peer] = fixture.instances;
    const controller = new AbortController();
    const drop = build_client(transport).slow.query(123, with_signal(controller.signal));
    const save = commonjs.build_client(wrap(transport)).save.mutate(789);
    const outcomes = Promise.all([assert.rejects(drop, { name: 'AbortError' }), save]);
    controller.abort();
    peer.dispatchEvent(new Event('open'));
    assert.deepEqual(peer.sent.map(p => [p.method, ...p.params]), [['save', 789]]);
    peer.message({ id: peer.sent[0].id, result: 'saved' });
    assert.equal((await outcomes)[1], 'saved');
    transport.close();
  });
}

for (const manual of [false, true]) {
  test(`closing in on_end after ${manual ? 'manual unsubscribe' : 'server completion'} emits one terminal event`, async (t) => {
    const fixture = sockets(t);
    const transport = ws('ws://example.test', fixture);
    const [peer] = fixture.instances;
    peer.dispatchEvent(new Event('open'));
    const events = [];
    const stop = build_client(transport).countdown.subscribe({
      on_data: value => events.push(value),
      on_end: () => { events.push('end'); transport.close(); },
      on_error: err => events.push(err.message),
    });
    peer.message({ id: peer.sent[0].id, result: 'sub' });
    const notify = result => peer.message({ method: 'countdown_notif', params: { subscription: 'sub', result } });
    notify(1);
    if (!manual) notify({ close_stream: 'sub', count: 2 });
    notify(null);
    await new Promise(setImmediate);
    stop();
    stop();
    await new Promise(setImmediate);
    assert.deepEqual(events, [1, null, 'end']);
    assert.deepEqual(peer.sent.map(p => p.method), manual ? ['countdown', 'countdown_unsub'] : ['countdown']);
  });
}

test('multi sets up and tears down subscriptions on their own connection', async (t) => {
  const fixture = sockets(t);
  const http = [];
  const transport = multi('http://example.test', { ws: fixture, http: { fetch: async (...args) => {
    http.push(args);
    const [url, init] = args;
    const { id } = JSON.parse(init.body ?? decodeURIComponent(new URL(url).searchParams.get('input')));
    return Response.json({ jsonrpc: '2.0', id, result: true });
  } } });
  const resume = Promise.withResolvers();
  const entered = Promise.withResolvers();
  let pause = true;
  const api = build_client({ ...transport, async query(...args) {
    if (pause) { entered.resolve(); await resume.promise; }
    return transport.query(...args);
  } });
  const seen = [];
  async function watch(peer, label) {
    const stop = api.watch.subscribe(label, { on_data: v => seen.push([label, v]) });
    assert.equal(peer.sent.at(-1)?.method, 'watch');
    peer.message({ id: peer.sent.at(-1).id, result: 7 });
    peer.message({ method: 'watch_notif', params: { subscription: 7, result: 'item' } });
    await new Promise(setImmediate);
    return stop;
  }
  const [first] = fixture.instances;
  first.dispatchEvent(new Event('open'));
  const old = await watch(first, 'first');
  old();
  await entered.promise;
  first.dispatchEvent(new Event('close'));
  t.mock.timers.tick(500);
  const second = fixture.instances[1];
  second.dispatchEvent(new Event('open'));
  const current = await watch(second, 'second');
  pause = false;
  resume.resolve();
  await new Promise(setImmediate);
  second.message({ method: 'watch_notif', params: { subscription: 7, result: 'still live' } });
  current();
  await new Promise(setImmediate);
  assert.deepEqual(second.sent.map(p => [p.method, ...p.params]), [['watch', 'second'], ['watch_unsub', 7]]);
  assert.deepEqual(seen, [['first', 'item'], ['second', 'item'], ['second', 'still live']]);
  assert.equal(await api.watch_unsub.query(7), true); // A unary name alone never selects WS.
  assert.equal(await api.watch.mutate('plain'), true);
  assert.deepEqual(http.map(([, init]) => init.method), ['GET', 'POST']);
  transport.close();
});

test('multi.close aborts its HTTP work, closes its socket and refuses new work', async (t) => {
  const fixture = sockets(t);
  const calls = [];
  const fetch = (_, { signal, method }) => new Promise((_, reject) => {
    calls.push(method);
    signal.addEventListener('abort', () => reject(signal.reason));
  });
  const transport = multi('http://example.test', { ws: fixture, http: { fetch } });
  const api = build_client(transport);
  const get = api.lookup.query();
  const post = api.save.mutate();
  transport.close();
  transport.close();
  await Promise.all([get, post, api.save.mutate()].map(p => assert.rejects(p, /closed/i)));
  assert.deepEqual(calls, ['GET', 'POST']);
  assert.throws(() => transport.subscribe('new'), /closed/i);
  t.mock.timers.tick(60_000);
  assert.equal(fixture.instances.length, 1);
  assert.equal(fixture.instances[0].closes, 1);
});

for (const queued of [true, false]) {
  test(`canceling a ${queued ? 'queued' : 'sent'} ws mutation leaves the concurrent query intact`, async (t) => {
    const fixture = sockets(t);
    const transport = ws('ws://example.test', fixture);
    const api = build_client(transport);
    const [peer] = fixture.instances;
    if (!queued) peer.dispatchEvent(new Event('open'));
    await assert.rejects(api.lookup.query(with_signal(AbortSignal.abort())), { name: 'AbortError' });
    const controller = new AbortController();
    const live = new AbortController();
    const drop = api.save.mutate('old', with_signal(controller.signal));
    const keep = api.lookup.query({ signal: 'green' }, with_signal(live.signal));
    const reason = new Error('superseded');
    controller.abort(reason);
    await assert.rejects(drop, e => e === reason);
    if (queued) peer.dispatchEvent(new Event('open'));
    assert.deepEqual(peer.sent.map(p => p.params), queued ? [[{ signal: 'green' }]] : [['old'], [{ signal: 'green' }]]);
    if (!queued) peer.message({ id: peer.sent[0].id, error: { code: -32000, message: 'late rejection' } });
    peer.message({ id: peer.sent.at(-1).id, result: 'current' });
    assert.equal(await keep, 'current');
    assert.equal(getEventListeners(controller.signal, 'abort').length, 0);
    assert.equal(getEventListeners(live.signal, 'abort').length, 0);
    assert.equal(peer.closes, 0);
    const pending = api.lookup.query(with_signal(live.signal));
    transport.close();
    await assert.rejects(pending, /closed/i);
    assert.equal(getEventListeners(live.signal, 'abort').length, 0);
    t.mock.timers.tick(60_000);
    assert.equal(fixture.instances.length, 1);
  });
}
