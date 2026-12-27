import { initSync, rpc, Session } from "./pkg/qubit_worker_example.js";
import module from "./pkg/qubit_worker_example_bg.wasm";

initSync({ module });

function upgrade() {
  const [client, server] = Object.values(new WebSocketPair());
  server.accept();
  let session = new Session((text) => server.send(text));
  function close(code) {
    if (!session) return;
    session.free();
    session = null;
    try {
      server.close(code);
    } catch {
      // The peer may already have closed the socket.
    }
  }
  server.addEventListener("message", ({ data }) => {
    if (typeof data !== "string") return close(1003);
    if (!session?.message(data)) close(1013);
  });
  server.addEventListener("close", () => close(1000));
  server.addEventListener("error", () => close(1011));
  return new Response(null, { status: 101, webSocket: client });
}

function parseError() {
  return Response.json(
    { jsonrpc: "2.0", id: null, error: { code: -32700, message: "Parse error" } },
    { status: 400, headers: { "Cache-Control": "no-store" } },
  );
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
      const inputs = url.searchParams.getAll("input");
      if (inputs.length === 0) return new Response(null, { status: 400 });
      if (inputs.length > 1) return parseError();
      input = inputs[0];
      try {
        // URLSearchParams replaces malformed UTF-8 with U+FFFD. Check the
        // original bytes before accepting a potentially changed request ID.
        if (input.includes("�")) {
          const raw = url.search.slice(1).split("&").find(part => new URLSearchParams(`?${part}`).has("input"));
          decodeURIComponent(raw);
        }
        // Only Qubit's extra document encoding needs another pass. Percent
        // escapes inside JSON already decoded by URLSearchParams are data.
        if (input.trimStart().startsWith("%")) input = decodeURIComponent(input);
      } catch {
        return parseError();
      }
    } else if (request.method === "POST") {
      if (request.headers.get("Content-Type")?.split(";")[0].trim().toLowerCase() !== "application/json") {
        return new Response(null, { status: 415 });
      }
      const body = await request.arrayBuffer();
      try {
        input = new TextDecoder("utf-8", { fatal: true }).decode(body);
      } catch {
        return parseError();
      }
    } else {
      return new Response(null, { status: 405, headers: { Allow: "GET, POST" } });
    }
    const reply = await rpc(input, request.method === "POST");
    if (!reply) return new Response(null, { status: 204, headers: { "Cache-Control": "no-store" } });
    return new Response(reply, { headers: { "Content-Type": "application/json", "Cache-Control": "no-store" } });
  },
};
