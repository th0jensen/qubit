import type { Transport } from ".";
import { encode_request, parse_response } from "../jsonrpc";

export type HttpOptions = {
  fetch?: typeof fetch;
};

function parse_reply(text: string, id: string | number) {
  const reply = parse_response(text);
  if (reply?.type === "message") return null;
  if (reply && reply.id !== id) {
    throw new Error("Cannot correlate HTTP response with RPC request", {
      cause: reply.type === "error" ? reply.value : undefined,
    });
  }
  return reply;
}

export function http(host: string, http_options?: HttpOptions) {
  const fetch_impl = http_options?.fetch || fetch;

  return {
    query: async (id, payload, signal?: AbortSignal) => {
      signal?.throwIfAborted();
      // Create a temporary URL with a fallback host to appease the URL constructor
      const temp_url = new URL(host, "http://example.com");

      // Set the search parameters, to let it do the processing for us
      temp_url.searchParams.set("input", encodeURIComponent(encode_request(payload)));

      // Use the original host, but replace anything after the `?` with our modified query parameters
      const url = `${host.replace(/\?.*$/, "")}?${temp_url.searchParams.toString()}`;

      const res = await fetch_impl(url, {
        method: "GET",
        mode: "cors",
        signal,
      });

      return parse_reply(await res.text(), id);
    },
    mutate: async (id, payload, signal?: AbortSignal) => {
      signal?.throwIfAborted();
      const res = await fetch_impl(host, {
        method: "POST",
        signal,
        mode: "cors",
        headers: { "Content-Type": "application/json" },
        body: encode_request(payload),
      });

      return parse_reply(await res.text(), id);
    },
  } satisfies Transport;
}
