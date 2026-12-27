import assert from 'node:assert/strict';
import { once } from 'node:events';
import { WebSocket } from 'ws';
import { build_client, http, plain_http, ws } from '../dist/index.js';

const timeout = setTimeout(() => { throw new Error('Native round trip timed out'); }, 10000);
const sockets = [], requests = [], frames = [];
class Peer extends WebSocket {
  constructor(host) {
    super(host);
    sockets.push(this);
    this.on('message', raw => frames.push(JSON.parse(raw)));
  }
  send(raw) {
    requests.push(JSON.parse(raw));
    super.send(raw);
  }
}
const transport = ws(process.argv[2], { WebSocket: Peer });
const api = build_client(transport);
const errors = [], values = [];
async function subscribe(method, ...args) {
  const done = Promise.withResolvers();
  const stop = api[method].subscribe(...args, {
    on_data: value => values.push(value),
    on_error(error) { errors.push(error); done.resolve(); },
    on_end: done.resolve,
  });
  await done.promise;
  stop(); stop();
}

try {
  const base = process.argv[2].replace(/^ws:/, 'http:') + '/plain';
  const plain = build_client(plain_http(`${base}/?tenant=2&args=stale#client`));
  assert.equal(await plain.empty.query(), null);
  assert.equal(await plain.catalog['item.lookup'].query('a+b & #茶'), 'a+b & #茶');
  assert.equal(await plain.catalog.subtract.mutate(11, 3), 8);
  await assert.rejects(plain.catalog.subtract.mutate(5), { code: -32602, message: 'Invalid params' });
  await assert.rejects(plain.catalog.subtract.query(11, 3), /405/);
  await assert.rejects(plain.events.query(7), { code: -32601 });

  await subscribe('events', 'private');
  await subscribe('empty'); // A null unary result is not a subscription ID.
  await subscribe('events', 7);
  assert.deepEqual(errors.map(e => e.message), ['Invalid params', 'Invalid subscription ID in acknowledgement']);
  assert.equal(errors[0].cause.code, -32602);
  assert.deepEqual(values, [null, 7]);
  assert.deepEqual(frames.filter(f => f.method).map(f => f.method), ['qubit.item', 'qubit.item', 'events_notif']);

  const closed = once(sockets[0], 'close');
  sockets[0].terminate();
  await closed;
  await subscribe('events', 9);
  assert.equal(sockets.length, 2);
  assert.deepEqual(values, [null, 7, null, 9]);
  assert.equal(errors.length, 2);
  assert.deepEqual(requests.map(r => r.method), ['events', 'empty', 'events', 'events']);

  // A legacy request on the very same connection must still get legacy data frames.
  const peer = sockets[1];
  const legacy = [];
  const done = Promise.withResolvers();
  peer.on('message', raw => {
    const frame = JSON.parse(raw);
    if (frame.method) legacy.push(frame);
    if (legacy.length === 3) done.resolve();
  });
  // Use the low-level transport so the acknowledgement is still correlated.
  await transport.mutate(99, { jsonrpc: '2.0', method: 'events', id: 99, params: [3] });
  await done.promise;
  assert.deepEqual(legacy.map(f => f.method), Array(3).fill('events_notif'));
  assert.deepEqual(legacy.map(f => f.params.result), [null, 3, { close_stream: legacy[0].params.subscription, count: 2 }]);

  const max = 2n ** 128n - 1n;
  for (const client of [plain, api, build_client(http(process.argv[2].replace(/^ws:/, 'http:')))]) {
    for (const n of [7n, 2n ** 53n - 1n, 2n ** 53n, 2n ** 53n + 1n, 2n ** 63n - 1n, 2n ** 127n - 1n]) {
      for (const value of [n, -n, -n - 1n]) {
        const expected = Number.isSafeInteger(Number(value)) ? Number(value) : value;
        assert.equal(await client.echo.query(value), expected);
      }
    }
    assert.deepEqual(await client.save.mutate(max, 7n, 0.25), [max, 7, 0.25]);
    await assert.rejects(client.save.mutate(max + 1n, 7, 0.25), { code: -32602 });
    for (const measurement of [{ Named: { value: -2, offset: -9007199254740993n } }, { Pair: [1, 9007199254740993n] }]) {
      assert.deepEqual(await client.measure.query(measurement), measurement);
    }
  }
  const wide = 2n ** 64n - 1n;
  await subscribe('samples', wide);
  assert.deepEqual(values.at(-1), [{ id: wide, pair: [7, String(wide)], count: 1, offsets: [-7], next: null, limit: 5, delta: -1 }]);
} finally {
  clearTimeout(timeout);
  transport.close();
}
