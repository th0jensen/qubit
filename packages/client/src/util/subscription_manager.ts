import type { RpcSubscriptionMessage } from "../jsonrpc";
import type { Transport } from "../transport";

export function create_subscription_manager() {
  const listeners = new Map<
    string | number,
    {
      data?: (value: unknown, item?: boolean) => void;
      disconnect?: (error: Error) => void;
    }
  >();

  const register: NonNullable<Transport["subscribe"]> = (id, data, disconnect) => {
    if (listeners.has(id)) throw new Error("Subscription ID already in use");
    const listener = { data, disconnect };
    listeners.set(id, listener);
    return () => {
      if (listeners.get(id) === listener) listeners.delete(id);
    };
  };

  return {
    register,
    handle(message: RpcSubscriptionMessage<unknown>) {
      listeners.get(message.id)?.data?.(message.value, message.item);
    },
    clear(error: Error) {
      const previous = [...listeners.values()];
      listeners.clear();
      for (const listener of previous) listener.disconnect?.(error);
    },
  };
}
