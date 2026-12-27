import { initSync, rpc, Session } from "./pkg/qubit_worker_example.js";
import module from "./pkg/qubit_worker_example_bg.wasm";

initSync({ module });

function upgrade() {
  const [client, server] = Object.values(new WebSocketPair());
  server.accept();
  let session = new Session((text) => server.send(text));
  function close(code) {
    session?.free();
    session = undefined;
    server.close(code);
  }
  server.addEventListener("message", ({ data }) => {
    if (typeof data !== "string") return close(1003);
    session?.message(data);
  });
  server.addEventListener("close", () => close(1000));
  server.addEventListener("error", () => close(1011));
  return new Response(null, { status: 101, webSocket: client });
}

export default {
  async fetch(request) {
    const url = new URL(request.url);
    if (url.pathname !== "/rpc") return new Response(null, { status: 404 });
    if (request.headers.has("Upgrade")) {
      if (request.method === "GET" && request.headers.get("Upgrade").toLowerCase() === "websocket") return upgrade();
      return new Response(null, { status: 426 });
    }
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
    const reply = await rpc(input, request.method === "POST");
    if (!reply) return new Response(null, { status: 204, headers: { "Cache-Control": "no-store" } });
    return new Response(reply, { headers: { "Content-Type": "application/json", "Cache-Control": "no-store" } });
  },
};
