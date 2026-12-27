import assert from 'node:assert/strict';
import { getEventListeners, once } from 'node:events';
import test from 'node:test';
import { WebSocket, WebSocketServer } from 'ws';
import { build_client, http, multi, with_signal, ws } from '../dist/index.js';

function fixture(t, factory = ws) {
  const sockets = [];
  class Peer extends EventTarget {
    sent = [];
    closes = 0;
    constructor() { super(); sockets.push(this); }
    send(raw) { this.sent.push(JSON.parse(raw)); }
    close() { this.closes++; }
    reply(id, result) {
      this.dispatchEvent(new MessageEvent('message', { data: JSON.stringify({ jsonrpc: '2.0', id, result }) }));
    }
  }
  const options = { WebSocket: Peer };
  const transport = factory('/rpc', factory === multi ? { ws: options } : options);
  t.after(() => transport.close());
  return { sockets, peer: sockets[0], api: build_client(transport), transport };
}

test('operation names remain route segments until called', async () => {
  const calls = [];
  const api = build_client({
    async query(id, { method, params }) {
      calls.push(['query', method, params]);
      return { id, type: 'ok', value: 'read' };
    },
    async mutate(id, { method, params }, signal, acknowledge) {
      calls.push([acknowledge ? 'subscribe' : 'mutate', method, params]);
      acknowledge?.(7);
      return { id, type: 'ok', value: 7 };
    },
    subscribe() { return () => {}; },
  });

  assert.equal(await api.catalog.query.query(), 'read');
  assert.equal(await api.catalog.subscribe.mutate.mutate('x'), 7);
  const stop = api.catalog.mutate.subscribe.subscribe(3, () => {});
  assert.equal(await api.catalog.read.query(), 'read');
  stop();
  assert.deepEqual(calls, [
    ['query', 'catalog.query', []],
    ['mutate', 'catalog.subscribe.mutate', ['x']],
    ['subscribe', 'catalog.mutate.subscribe', [3]],
    ['query', 'catalog.read', []],
    ['query', 'catalog.mutate.subscribe_unsub', [7]],
  ]);
});

test('duplicate payload keys do not disconnect unrelated pending calls', async t => {
  const { api, peer } = fixture(t);
  peer.dispatchEvent(new Event('open'));
  const both = Promise.all([api.read.query(), api.save.mutate()]);
  peer.dispatchEvent(new MessageEvent('message', {
    data: '{"jsonrpc":"2.0","id":0,"result":{"id":1,"id":9007199254740993}}',
  }));
  peer.reply(1, 'saved');
  assert.deepEqual(await both, [{ id: 9007199254740993n }, 'saved']);
  assert.equal(peer.closes, 0);
});

test('fractional tokens cannot acknowledge, route or close a subscription', async t => {
  const fraction = '1.00000000000000001';
  for (const [ack, sub, result] of [
    [fraction], [1, fraction, '7'], [1, 1, `{"close_stream":1,"count":${fraction}}`],
    [1, 1, `{"close_stream":${fraction},"count":0}`],
  ]) {
    const { api, peer } = fixture(t);
    peer.dispatchEvent(new Event('open'));
    const send = body => peer.dispatchEvent(new MessageEvent('message', { data: `{"jsonrpc":"2.0",${body}}` }));
    const done = Promise.withResolvers();
    api.watch.subscribe({ on_error: done.resolve, on_end: done.reject, on_data: done.reject });
    send(`"id":0,"result":${ack}`);
    if (sub) send(`"method":"watch_notif","params":{"subscription":${sub},"result":${result}}`);
    assert.match((await done.promise).message, /Invalid subscription ID|cannot correlate/);
  }
});

for (const factory of [ws, multi]) {
  test(`${factory.name}: a send failure after close must not schedule a reconnect`, async t => {
    const { peer, transport, api } = fixture(t, factory);
    peer.dispatchEvent(new Event('open'));
    peer.send = () => {
      transport.close();
      throw new Error('send failed');
    };
    const timer = t.mock.method(globalThis, 'setTimeout');
    const error = await new Promise(on_error => api.watch.subscribe({ on_error }));
    assert.match(error.message, /closed/);
    assert.equal(timer.mock.callCount(), 0);
  });

  test(`${factory.name}: close stops reconnects both while open and during backoff`, t => {
    t.mock.timers.enable({ apis: ['setTimeout'] });
    const open = fixture(t, factory);
    const backoff = fixture(t, factory);
    const lost = fixture(t, factory);
    for (const { peer } of [open, backoff, lost]) peer.dispatchEvent(new Event('open'));
    open.transport.close();
    for (const { peer } of [open, backoff, lost]) peer.dispatchEvent(new Event('close'));
    t.mock.timers.tick(250);
    assert.equal(lost.sockets.length, 1);
    backoff.transport.close();
    t.mock.timers.tick(1000);
    assert.equal(open.sockets.length, 1);
    assert.equal(backoff.sockets.length, 1);
    assert.equal(lost.sockets.length, 2);
  });
}

test('queued aborts cost nothing, sparse sent cancellations cannot displace a live write', async t => {
  const { peer, api, transport } = fixture(t);
  async function cancel() {
    const controller = new AbortController();
    const call = api.read.query(with_signal(controller.signal));
    controller.abort();
    await assert.rejects(call, { name: 'AbortError' });
    assert.equal(getEventListeners(controller.signal, 'abort').length, 0);
  }
  await cancel();
  api.watch.subscribe(() => {})();
  peer.dispatchEvent(new Event('open'));
  assert.deepEqual(peer.sent, []);
  const write = api.save.mutate(7);
  const other = build_client(transport);
  for (let i = 0; i < 1023 * 5; i++) {
    const control = other.control.query();
    peer.reply(peer.sent.at(-1).id, i);
    assert.equal(await control, i);
    if (i % 5 === 4) await cancel();
  }
  await assert.rejects(api.extra.mutate(), /capacity/);
  assert.equal(peer.sent.length, 1 + 1023 * 6);
  assert.equal(peer.closes, 0);
  peer.reply(peer.sent[6].id, 'late');
  const next = api.more.query();
  peer.reply(peer.sent[0].id, 'saved');
  peer.reply(peer.sent.at(-1).id, 'fresh');
  assert.equal(await write, 'saved');
  assert.equal(await next, 'fresh');
  assert.deepEqual(peer.sent.filter(x => x.method === 'save').map(x => x.params), [[7]]);
});

for (const duplicate of ['completed gap', 'second late reply']) {
  test(`reject an uncorrelated ${duplicate}`, async t => {
    const { peer, api } = fixture(t);
    peer.dispatchEvent(new Event('open'));
    const controller = new AbortController();
    const first = api.read.query(with_signal(controller.signal));
    const middle = api.read.query();
    const last = api.read.query(with_signal(controller.signal));
    peer.reply(1, 'ok');
    controller.abort();
    await Promise.all([assert.rejects(first), assert.rejects(last)]);
    assert.equal(await middle, 'ok');
    const live = api.save.mutate();
    if (duplicate === 'second late reply') peer.reply(0, 'late');
    assert.equal(peer.closes, 0);
    peer.reply(duplicate === 'completed gap' ? 1 : 0, 'duplicate');
    await assert.rejects(live, /correlate/);
    assert.equal(peer.closes, 1);
  });
}

test('reconnect retires listeners and only sends fresh work', async t => {
  const { peer, api, sockets, transport } = fixture(t);
  peer.dispatchEvent(new Event('open'));
  const errors = [];
  const stop = api.watch.subscribe({ on_error: error => errors.push(error.message) });
  peer.reply(0, 8);
  const write = api.save.mutate();
  peer.dispatchEvent(new Event('error'));
  await assert.rejects(write, /disconnected/);
  stop();
  assert.deepEqual(errors, ['WebSocket disconnected']);
  for (const name of ['open', 'message', 'error', 'close']) assert.equal(getEventListeners(peer, name).length, 0);
  const fresh = api.read.query();
  await new Promise(resolve => setTimeout(resolve, 550));
  assert.equal(sockets.length, 2);
  const replacement = sockets[1];
  replacement.dispatchEvent(new Event('open'));
  assert.deepEqual(replacement.sent.map(x => x.method), ['read']);
  peer.reply(replacement.sent[0].id, 'stale');
  replacement.reply(replacement.sent[0].id, 'fresh');
  assert.equal(await fresh, 'fresh');
  const pending = api.save.mutate();
  transport.close(); transport.close();
  assert.equal(replacement.closes, 1);
  await assert.rejects(pending, /closed/);
  await assert.rejects(api.read.query(), /closed/);
});

test('HTTP cancellation stays out of arguments and close aborts remaining fetches', async () => {
  const requests = [];
  const transport = http('/rpc', { fetch: (_, init) => new Promise((_, reject) => {
    requests.push(init);
    init.signal.addEventListener('abort', () => reject(init.signal.reason));
  }) });
  const api = build_client(transport);
  const controller = new AbortController();
  const write = api.save.mutate({ signal: 'data' }, with_signal(controller.signal));
  const read = api.read.query();
  assert.deepEqual(JSON.parse(requests[0].body).params, [{ signal: 'data' }]);
  controller.abort();
  await assert.rejects(write, { name: 'AbortError' });
  assert.equal(requests[1].signal.aborted, false);
  transport.close();
  await assert.rejects(read, /closed/);
  await assert.rejects(api.read.query(), /closed/);
  assert.equal(requests.length, 2);
});

test('real peer: negotiated items, legacy close, rejection and early stop', { timeout: 5000 }, async t => {
  const server = new WebSocketServer({ host: '127.0.0.1', port: 0 });
  await once(server, 'listening');
  const transport = multi(`ws://127.0.0.1:${server.address().port}`, { ws: { WebSocket } });
  t.after(() => { transport.close(); for (const peer of server.clients) peer.terminate(); server.close(); });
  const [peer] = await once(server, 'connection');
  const send = frame => peer.send(JSON.stringify({ jsonrpc: '2.0', ...frame }));
  const notify = (method, result) => send({ method, params: { subscription: 7, result } });
  const calls = [];
  const unsubscribed = Promise.withResolvers();
  const router = build_client(transport).stats;
  const rejection = { code: -32602, message: 'Invalid params' };
  const marker = { close_stream: 7, count: 1 };
  peer.on('message', raw => {
    const call = JSON.parse(raw);
    calls.push(call);
    const { id, method } = call;
    if (method === 'stats.denied') return send({ id, error: rejection });
    if (method === 'stats.idle_unsub') {
      unsubscribed.resolve();
      return send({ id, result: true });
    }
    send({ id, result: 7 });
    if (method === 'stats.legacy') {
      notify('legacy_notif', marker);
      notify('legacy_notif', null);
    } else if (method === 'stats.modern' && call['x-qubit-stream'] === 2) {
      notify('qubit.item', null);
      notify('qubit.item', marker);
      notify('modern_notif', { close_stream: 7, count: 2 });
    }
  });
  const events = [];
  for (const name of ['modern', 'legacy', 'denied', 'idle']) {
    const done = Promise.withResolvers();
    const stop = router[name].subscribe({
      on_data: value => events.push(value),
      on_end() { events.push('end'); done.resolve(); },
      on_error(error) { events.push(error); done.resolve(); },
    });
    if (name === 'idle' || name === 'denied') stop();
    await done.promise;
    stop(); stop();
  }
  await unsubscribed.promise;
  assert.deepEqual(events.slice(0, 5), [null, marker, 'end', null, 'end']);
  assert.ok(events[5] instanceof Error);
  assert.deepEqual(events[5].cause, rejection);
  assert.deepEqual(events.slice(6), ['end']);
  assert.deepEqual(calls.map(x => x.method), ['stats.modern', 'stats.legacy', 'stats.denied', 'stats.idle', 'stats.idle_unsub']);
  assert.deepEqual(calls.at(-1).params, [7]);
  assert.equal(calls.at(-1)['x-qubit-stream'], undefined);
});
