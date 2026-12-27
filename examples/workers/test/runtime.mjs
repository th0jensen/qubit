import { fileURLToPath } from "node:url";
import { Miniflare } from "miniflare";

// Load the example entry point and its imports, including the compiled Wasm.
export function startWorker() {
  const rootPath = fileURLToPath(new URL("../", import.meta.url));
  return new Miniflare({
    rootPath,
    compatibilityDate: "2025-10-01",
    modules: true,
    scriptPath: "worker.js",
    modulesRules: [
      { type: "ESModule", include: ["**/*.js"] },
      { type: "CompiledWasm", include: ["**/*.wasm"] },
    ],
  });
}
