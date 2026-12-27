import type { RpcSubscriptionMessage } from "../jsonrpc";

type SubscriptionHandler = (value: unknown) => void;
type Subscription = { queue: unknown[]; handler?: SubscriptionHandler; on_disconnect?: (error: Error) => void };

/**
 * Collects incoming messages until a handler is registered for them. Once a handler is
 * registered, all previous messages will be replayed.
 */
export function create_subscription_manager() {
  // A retired ID has no handler or payload queue. Only a new setup acknowledgement
  // (or explicit registration) may open that ID again on this connection.
  const subscriptions = new Map<string | number, Subscription | null>();

  function get_subscription(id: string | number): Subscription {
    let subscription = subscriptions.get(id);
    if (!subscription) {
      subscription = { queue: [] };
      subscriptions.set(id, subscription);
    }

    return subscription;
  }

  return {
    acknowledge: get_subscription,
    /** Handle an incoming message */
    handle: (message: RpcSubscriptionMessage<unknown>) => {
      if (subscriptions.get(message.id) === null) return;
      // Fetch the subscription (creating it if it doesn't exist)
      const subscription = get_subscription(message.id);

      // If the handler doesn't exist, save it for later
      if (!subscription.handler) {
        subscription.queue.push(message.value);
        return;
      }

      // Pass the message value on to the handler
      subscription.handler(message.value);
    },

    /** Register a handler for when new data arrives for a given subscription. */
    register: (id: string | number, handler: SubscriptionHandler, on_disconnect?: (error: Error) => void) => {
      const subscription = get_subscription(id);

      // Make sure the handler won't be over written
      if (subscription.handler) {
        console.error(`attempted to subscribe to a subscription multiple times (subscription ID: ${id})`);
        return;
      }

      // Save the handler
      subscription.handler = handler;
      subscription.on_disconnect = on_disconnect;

      // Empty out anything that's currently in the queue
      for (const value of subscription.queue) {
        if (subscriptions.get(id) !== subscription) break;
        handler(value);
      }
      subscription.queue = [];
    },

    /** Remove the given subscription. */
    remove: (id: string | number) => {
      subscriptions.set(id, null);
    },
    clear: (error?: Error) => {
      if (error) {
        for (const subscription of subscriptions.values()) {
          if (subscription?.on_disconnect) {
            const notify = subscription.on_disconnect;
            queueMicrotask(() => notify(error));
          }
        }
      }
      subscriptions.clear();
    },
  };
}
