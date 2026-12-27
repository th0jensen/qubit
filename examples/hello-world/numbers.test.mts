import * as esm from "@qubit-rs/client";
import cjs = require("@qubit-rs/client");

// Bindings and callers can resolve opposite declaration entry points.
type CjsServer = {
  count: cjs.Query<[], number>;
  size: cjs.Mutation<[], number, true>;
  wide: cjs.Query<[bigint], bigint>;
};
type EsmServer = {
  count: esm.Query<[], number>;
  size: esm.Mutation<[], number, true>;
  wide: esm.Query<[bigint], bigint>;
};

const fromCjs = esm.build_client<CjsServer>(esm.http("/rpc"));
const fromEsm = cjs.build_client<EsmServer>(cjs.http("/rpc"));

// Check both directions independently so a union cannot mask a missing hint.
type Expected = [number, number | bigint, number | bigint];
type Exact<T extends Expected> = Expected extends T ? true : false;
if (false) {
  const cjsResults = await Promise.all([fromCjs.count.query(), fromCjs.size.mutate(), fromCjs.wide.query(7n)]);
  const esmResults = await Promise.all([fromEsm.count.query(), fromEsm.size.mutate(), fromEsm.wide.query(7)]);
  true satisfies Exact<typeof cjsResults>;
  true satisfies Exact<typeof esmResults>;
}
