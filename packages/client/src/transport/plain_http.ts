import { stringify } from "lossless-json";
import type { HttpOptions, Transport } from ".";
import type { RpcRequest, RpcResponse } from "../jsonrpc";

const accept = "application/vnd.qubit.tagged+json";

function decode(_key: string, value: unknown): unknown {
  if (typeof value !== "string") return value;
  if (value.startsWith("s")) return value.slice(1);
  if (value.startsWith("r")) return JSON.parse(value.slice(1));
  if (/^i-?(0|[1-9]\d*)$/.test(value)) return BigInt(value.slice(1));
  throw new TypeError("Invalid plain HTTP string tag");
}

/** Call an opt-in plain HTTP router mounted under the given path or absolute URL. */
export function plain_http(base: string, options?: HttpOptions) {
  // Keep relative paths relative, including when fetch runs outside a browser.
  const [address = "", fragment = ""] = base.split(/(#.*)/s, 2);
  const [root = "", search] = address.split(/\?(.*)/s, 2);
  const prefix = root.replace(/\/$/, "");

  const send = async (
    verb: "GET" | "POST",
    id: string | number,
    payload: RpcRequest,
    signal?: AbortSignal,
  ): Promise<RpcResponse<unknown>> => {
    signal?.throwIfAborted();
    const path = payload.method.split(".").map(encodeURIComponent).join("/");
    // Keep unsafe JS numbers on Serde's floating-point path, even inside
    // objects. Integer parameters reject them; bigint still uses exact digits.
    const args = stringify(payload.params, null, undefined, [
      {
        test: (value) => typeof value === "number" && Number.isInteger(value) && !Number.isSafeInteger(value),
        stringify: (value) => (value as number).toExponential(),
      },
    ]);
    if (args === undefined) throw new TypeError("Plain HTTP arguments must be JSON serializable");
    const query = new URLSearchParams(search);
    if (verb === "GET" && args !== "[]") query.set("args", args);
    else query.delete("args");
    const url = `${prefix}/${path}${query.size ? `?${query}` : ""}${fragment}`;
    const request = options?.fetch ?? fetch;
    const response =
      verb === "GET"
        ? await request(url, {
            method: verb,
            signal,
            headers: { accept },
          })
        : await request(url, {
            method: verb,
            signal,
            headers: { accept, "Content-Type": "application/json" },
            body: args,
          });
    if (!response.ok) {
      if (response.headers.get("Content-Type")?.startsWith("application/json")) {
        const error = await response.json();
        if (typeof error?.code === "number" && typeof error.message === "string") {
          return { type: "error", id, value: error };
        }
      }
      throw new Error(`Plain HTTP request failed: ${response.status}`);
    }
    const mime = response.headers.get("Content-Type")?.split(";", 1)[0]?.trim().toLowerCase();
    if (mime !== accept) throw new TypeError(`Expected plain HTTP Content-Type ${accept}`);
    return { type: "ok", id, value: JSON.parse(await response.text(), decode) };
  };

  return {
    query: (id, payload, signal?: AbortSignal) => send("GET", id, payload, signal),
    mutate: (id, payload, signal?: AbortSignal) => send("POST", id, payload, signal),
  } satisfies Transport;
}
