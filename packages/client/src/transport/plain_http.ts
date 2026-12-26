import type { HttpOptions, Transport } from ".";
import type { RpcRequest, RpcResponse } from "../jsonrpc";

/** Call an opt-in plain HTTP router mounted under the given path or absolute URL. */
export function plain_http(base: string, options?: HttpOptions) {
  const send = async (
    verb: "GET" | "POST",
    id: string | number,
    payload: RpcRequest,
    signal?: AbortSignal,
  ): Promise<RpcResponse<unknown>> => {
    signal?.throwIfAborted();
    const path = payload.method.split(".").map(encodeURIComponent).join("/");
    const url = `${base.replace(/\/$/, "")}/${path}`;
    const args = JSON.stringify(payload.params);
    const request = options?.fetch ?? fetch;
    const response =
      verb === "GET"
        ? await request(args === "[]" ? url : `${url}?${new URLSearchParams({ args })}`, { method: verb, signal })
        : await request(url, { method: verb, signal, headers: { "Content-Type": "application/json" }, body: args });
    if (!response.ok) {
      if (response.headers.get("Content-Type")?.startsWith("application/json")) {
        const error = await response.json();
        if (typeof error?.code === "number" && typeof error.message === "string") {
          return { type: "error", id, value: error };
        }
      }
      throw new Error(`Plain HTTP request failed: ${response.status}`);
    }
    return { type: "ok", id, value: await response.json() };
  };

  return {
    query: (id, payload, signal?: AbortSignal) => send("GET", id, payload, signal),
    mutate: (id, payload, signal?: AbortSignal) => send("POST", id, payload, signal),
  } satisfies Transport;
}
