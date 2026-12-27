import type { Transport } from ".";
import { encode_request, parse_json, parse_response } from "../jsonrpc";

export type HttpOptions = {
  fetch?: typeof fetch;
};

export function http_lifetime() {
  const lifetime = new AbortController();

  function request_signal(signal?: AbortSignal) {
    lifetime.signal.throwIfAborted();
    signal?.throwIfAborted();
    return signal ? AbortSignal.any([lifetime.signal, signal]) : lifetime.signal;
  }

  return { request_signal, close: () => lifetime.abort(new Error("Transport is closed")) };
}

export function http(host: string, http_options?: HttpOptions) {
  const fetch_impl = http_options?.fetch || fetch;
  const { request_signal, close } = http_lifetime();
  return {
    close,
    query: async (_id, payload, signal?: AbortSignal) => {
      // Create a temporary URL with a fallback host to appease the URL constructor
      const temp_url = new URL(host, "http://example.com");

      // Set the search parameters, to let it do the processing for us
      temp_url.searchParams.set("input", encodeURIComponent(encode_request(payload)));

      // Use the original host, but replace anything after the `?` with our modified query parameters
      const url = `${host.replace(/\?.*$/, "")}?${temp_url.searchParams.toString()}`;

      const res = await fetch_impl(url, {
        method: "GET",
        signal: request_signal(signal),
        mode: "cors",
      });

      return parse_response(parse_json(await res.text()));
    },
    mutate: async (_id, payload, signal?: AbortSignal) => {
      const res = await fetch_impl(host, {
        method: "POST",
        signal: request_signal(signal),
        mode: "cors",
        headers: { "Content-Type": "application/json" },
        body: encode_request(payload),
      });

      return parse_response(parse_json(await res.text()));
    },
  } satisfies Transport;
}
