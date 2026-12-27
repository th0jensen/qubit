import assert from 'node:assert/strict';
import test from 'node:test';
import { runInNewContext } from 'node:vm';
import { build_client, http, plain_http } from '../dist/index.js';

const json = (body, status = 200) => new Response(body, { status, headers: { 'content-type': 'application/json' } });

test('undefined follows JSON.stringify and repeated keys keep the last token', async () => {
  for (const factory of [http, plain_http]) {
    const result = '{"id":1,"id":9007199254740993}';
    const api = build_client(factory('/', { fetch: async (_, { body }) => {
      const args = JSON.parse(body);
      assert.deepEqual(factory === http ? args.params : args, [{ id: 1 }, null, [null]]);
      return json(factory === http ? `{"jsonrpc":"2.0","id":0,"result":${result}}` : result);
    }}));
    assert.deepEqual(await api.save.mutate({ id: 1, nickname: undefined }, undefined, [undefined]), { id: 9007199254740993n });
  }
});

test('reject overflowing floats without rejecting large finite exponents', async () => {
  const plain = token => build_client(plain_http('/', { fetch: async () => json(`[${token}]`) })).read.query();
  assert.deepEqual(await plain('1e308'), [1e308]);
  await assert.rejects(plain('1e400'), /finite/);
  const api = build_client(http('/', { fetch: async () => json('{"jsonrpc":"2.0","id":0,"result":{"id":-1e400}}') }));
  await assert.rejects(api.read.query(), /Malformed/);
});

test('ordinary digits preserve zeros, keys, strings and floating point tokens', async () => {
  const bodies = [];
  const api = build_client(plain_http('/', { fetch: async (_, { body }) => {
    bodies.push(body);
    return json('[0,7,9007199254740993,9007199254740993.0,1e20,{"id":1.00000000000000001,"0":"007"}]');
  }}));
  const result = await api.save.mutate(0, [7n, 0n, { '0': '007', id: 9007199254740993n }]);
  assert.deepEqual(bodies, ['[0,[7,0,{"0":"007","id":9007199254740993}]]']);
  assert.deepEqual(result, [0, 7, 9007199254740993n, 9007199254740992, 1e20, { id: 1, '0': '007' }]);
  for (const value of [NaN, Infinity, -Infinity, 2 ** 53, -(2 ** 53), 1e30, Object(7n), Object(7),
    ...runInNewContext('[Object(7n), Object(7)]'), { toJSON() { assert.fail('must not run'); } }]) {
    await assert.rejects(api.save.mutate([{ value }]), TypeError);
  }
  assert.equal(bodies.length, 1);
});

test('error data is payload, but codes and correlation IDs must be integer tokens', async () => {
  const error = '{"code":-7,"message":"failed","data":{"id":9007199254740993,"code":1.25}}';
  for (const factory of [http, plain_http]) {
    const call = body => build_client(factory('/', { fetch: async () => json(factory === http
      ? `{"jsonrpc":"2.0","id":0,"error":${body}}` : body, 400) })).save.mutate();
    await assert.rejects(call(error), { code: -7, message: 'failed', data: { id: 9007199254740993n, code: 1.25 } });
    await assert.rejects(call(error.replace('-7', '-7.00000000000000001')), /Malformed|400/);
  }
  const api = build_client(http('/', { fetch: async () => json('{"jsonrpc":"2.0","id":1,"id":1.00000000000000001,"result":7}') }));
  await assert.rejects(api.read.query(), /Malformed/);
  await assert.rejects(api.read.query(), /Malformed/);
});
