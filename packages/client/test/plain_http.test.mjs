import assert from 'node:assert/strict';
import test from 'node:test';
import { build_client, plain_http, with_signal } from '../dist/index.js';

test('only args changes in the base query, and method components cannot change origin', async () => {
  const calls = [];
  const fetch = async (url, init) => {
    calls.push([url, init]);
    return Response.json('i42');
  };
  const api = build_client(plain_http('/v1/?org=a%2Bb&args=x&args=y#tab?z', { fetch }));
  assert.equal(await api.catalog.read.query('a+b'), 'i42');
  await api.read.query();
  await api.save.mutate();
  assert.deepEqual(calls.map(([url]) => url), [
    '/v1/catalog/read?org=a%2Bb&args=%5B%22a%2Bb%22%5D#tab?z',
    '/v1/read?org=a%2Bb#tab?z',
    '/v1/save?org=a%2Bb#tab?z',
  ]);
  assert.equal(calls[2][1].body, '[]');
  assert.equal(calls[2][1].redirect, 'error');
  const root = build_client(plain_http('/', { fetch }));
  for (const key of ['.evil', 'a..b', 'a.']) await assert.rejects(root[key].mutate(), /Empty method/);
  assert.equal(calls.length, 3);
  await root['//evil\\host?#'].query();
  assert.equal(calls[3][0], '/%2F%2Fevil%5Chost%3F%23');
});

test('plain HTTP distinguishes data, RPC errors and non-JSON failures', async () => {
  const error = { code: 17, message: 'missing', data: [0, '7'] };
  const call = (status, mime, body) => build_client(plain_http('/plain', {
    fetch: async () => new Response(body, { status, headers: { 'content-type': mime } }),
  })).read.query();
  const json = 'Application/JSON; charset=utf-8';
  assert.deepEqual(await call(200, json, JSON.stringify(error)), error);
  await assert.rejects(call(500, json, JSON.stringify(error)), error);
  await assert.rejects(call(502, json, 'bad gateway'), /502/);
  await assert.rejects(call(403, 'text/html', JSON.stringify(error)), /403/);
  await assert.rejects(call(200, 'text/plain', '42'), /application\/json/);
});

test('aborted, closed and subscription calls do not send another mutation', async () => {
  let calls = 0;
  const transport = plain_http('/', { fetch: (_, { signal }) => new Promise((_, reject) => {
    calls++;
    signal.addEventListener('abort', () => reject(signal.reason));
  }) });
  const api = build_client(transport);
  const controller = new AbortController();
  const write = api.save.mutate(with_signal(controller.signal));
  controller.abort();
  await assert.rejects(write, { name: 'AbortError' });
  await assert.rejects(api.save.mutate(with_signal(controller.signal)), { name: 'AbortError' });
  const failure = await new Promise(on_error => api.events.subscribe({ on_error }));
  assert.match(failure.message, /does not support subscriptions/);
  const read = api.read.query();
  transport.close();
  await assert.rejects(read, /closed/);
  await assert.rejects(api.save.mutate(), /closed/);
  assert.equal(calls, 2);
});
