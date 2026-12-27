import type { Transport } from ".";
import { type RpcRequest, type RpcResponse, encode_request, is_rpc_error, parse_json } from "../jsonrpc";
import { type HttpOptions, http_lifetime } from "./http";

/** Call a plain HTTP router at an absolute URL or a relative mount path. */
export function plain_http(base: string, options?: HttpOptions) {
  const { request_signal, close } = http_lifetime();
  const request = options?.fetch ?? fetch;
  // Keep relative paths relative for injected fetch implementations (including SSR).
  const [address = "", fragment = ""] = base.split(/(#.*)/s, 2);
  const [root = "", search] = address.split(/\?(.*)/s, 2);
  const prefix = root.replace(/\/+$/, "");

  async function send(
    method: "GET" | "POST",
    id: string | number,
    payload: RpcRequest,
    signal?: AbortSignal,
  ): Promise<RpcResponse<unknown>> {
    const active = request_signal(signal);
    const parts = payload.method.split(".");
    // An empty first component at a root mount would make the next one a hostname.
    if (parts.includes("")) throw new TypeError("Empty method component in plain HTTP path");
    const path = parts.map(encodeURIComponent).join("/");
    const args = encode_request(payload.params);
    const query = new URLSearchParams(search);
    if (method === "GET" && args !== "[]") query.set("args", args);
    else query.delete("args");
    const url = `${prefix}/${path}${query.size ? `?${query}` : ""}${fragment}`;
    const response = await request(url, {
      method,
      redirect: "error",
      signal: active,
      ...(method === "POST" && { headers: { "Content-Type": "application/json" }, body: args }),
    });
    const mime = response.headers.get("Content-Type")?.split(";", 1)[0]?.trim().toLowerCase();
    if (mime === "application/json") {
      const text = await response.text();
      active.throwIfAborted();
      if (response.ok) return { type: "ok", id, value: parse_json(text) };
      try {
        const value = parse_json(text);
        if (is_rpc_error(value)) return { type: "error", id, value };
      } catch {
        // Keep the HTTP status when a proxy sends a malformed error body.
      }
    }
    if (!response.ok) throw new Error(`Plain HTTP request failed: ${response.status}`);
    throw new TypeError("Expected plain HTTP Content-Type application/json");
  }

  return {
    close,
    query: (id, payload, signal?: AbortSignal) => send("GET", id, payload, signal),
    mutate: (id, payload, signal?: AbortSignal) => send("POST", id, payload, signal),
  } satisfies Transport;
}
