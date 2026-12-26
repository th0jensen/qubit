import { initSync, rpc } from "./pkg/qubit_worker_example.js";
import module from "./pkg/qubit_worker_example_bg.wasm";

initSync({ module });

export default {
  async fetch(request) {
    const url = new URL(request.url);
    if (url.pathname !== "/rpc") return new Response(null, { status: 404 });
    if (request.headers.has("Upgrade")) return new Response(null, { status: 426 });
    let input;
    if (request.method === "GET") {
      const encoded = url.searchParams.get("input");
      if (encoded === null) return new Response(null, { status: 400 });
      try {
        // Qubit's HTTP client applies encodeURIComponent before URLSearchParams.
        input = decodeURIComponent(encoded);
      } catch {
        return new Response(null, { status: 400 });
      }
    } else if (request.method === "POST") {
      if (request.headers.get("Content-Type")?.split(";")[0].trim().toLowerCase() !== "application/json") {
        return new Response(null, { status: 415 });
      }
      input = await request.text();
    } else {
      return new Response(null, { status: 405, headers: { Allow: "GET, POST" } });
    }
    const reply = await rpc(input);
    if (!reply) return new Response(null, { status: 204, headers: { "Cache-Control": "no-store" } });
    return new Response(reply, { headers: { "Content-Type": "application/json", "Cache-Control": "no-store" } });
  },
};
