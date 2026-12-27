import { build_client, http, with_signal } from "@qubit-rs/client";
import commonjs = require("@qubit-rs/client");
import type { QubitServer } from "./bindings.js";

// The quickstart bindings resolve the CommonJS declarations, while this caller resolves ESM.
const api = build_client<QubitServer>(http("/rpc"));
declare const signal: AbortSignal;
api.hello_world.query(with_signal(signal)) satisfies Promise<string>;
api.hello_world.query(commonjs.with_signal(signal)) satisfies Promise<string>;
