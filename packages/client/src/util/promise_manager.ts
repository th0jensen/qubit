import type { RpcResponse } from "../jsonrpc";

/**
 * Utility to create promises assigned with some ID, and later resolve them by referring to the
 * same ID.
 */
export function create_promise_manager() {
  const promises = new Map<
    string | number,
    { resolve: (response: RpcResponse<unknown>) => void; reject: (reason: unknown) => void }
  >();

  return {
    /** Send some payload, for a given ID */
    wait_for: (
      id: string | number,
      on_response?: (response: RpcResponse<unknown>) => void,
    ): Promise<RpcResponse<unknown>> => {
      return new Promise((resolve, reject) => {
        promises.set(id, {
          resolve(response) {
            on_response?.(response);
            resolve(response);
          },
          reject,
        });
      });
    },

    /** Resolve a response based on an ID */
    resolve: (response: RpcResponse<unknown>) => {
      if (response.id === null) return;
      const handler = promises.get(response.id);
      if (handler) {
        promises.delete(response.id);
        handler.resolve(response);
      }
    },
    reject: (id: string | number, reason: unknown) => {
      promises.get(id)?.reject(reason);
      promises.delete(id);
    },
    reject_all: (error: Error, except?: ReadonlyMap<string | number, unknown>) => {
      for (const [id, pending] of promises) {
        if (except?.has(id)) continue;
        promises.delete(id);
        pending.reject(error);
      }
    },
  };
}
