import { http, type Client, type MultiOptions, build_client, multi } from "@qubit-rs/client";
import { getContext, hasContext, setContext } from "svelte";

const CONTEXT_NAME = "__qubit-rs-svelte-context";

type SvelteQubitOptions = MultiOptions & {
  /**
   * Pass `browser` from `$app/environment` to reuse a client in the browser. Defaults to `false`.
   */
  browser?: boolean;
};

/**
 * Create a new Qubit instance.
 *
 * @param host - Host URL where the Qubit server is running.
 * @param options - Configuration for the underlying transport.
 */
export function create_qubit_api<Server>(host: string, options?: SvelteQubitOptions) {
  let browser_client: Client<Server> | undefined;

  function get_client(fetch?: LoadApiOptions["fetch"]) {
    const http_options = fetch ? { ...options?.http, fetch } : options?.http;
    if (options?.browser !== true) {
      return build_client<Server>(http(host, http_options));
    }

    browser_client ??= build_client<Server>(multi(host, { ...options, http: http_options }));
    return browser_client;
  }

  return {
    /**
     * Initialise the context so the API instance can be accessible within the application. This
     * should be run at the root layout, and only done once.
     */
    init_context: () => {
      setContext(CONTEXT_NAME, get_client());
    },

    /**
     * Fetch the API instance.
     */
    get_api: () => {
      if (!hasContext(CONTEXT_NAME)) {
        throw new Error("@qubit-rs/svelte: ensure that `init_context` has been called at the root layout.");
      }

      return getContext<Client<Server>>(CONTEXT_NAME);
    },

    load_api: ({ fetch }: LoadApiOptions): Client<Server> => get_client(fetch),
  };
}

type LoadApiOptions = {
  fetch: (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>;
  depends: (...deps: `${string}:${string}`[]) => void;
};
