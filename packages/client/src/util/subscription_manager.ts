import type { RpcSubscriptionMessage, SubscriptionScope } from "../jsonrpc";

type SubscriptionHandler = (value: unknown, item?: boolean) => void;
type Subscription = {
  id: string | number;
  queue: RpcSubscriptionMessage<unknown>[];
  handler?: SubscriptionHandler;
  loss?: AbortController;
  on_disconnect?: (error: Error) => void;
};

/**
 * Collects incoming messages until a handler is registered for them. Once a handler is
 * registered, all previous messages will be replayed.
 */
export function create_subscription_manager() {
  // Only acknowledgement (or explicit registration) opens an ID. Notifications
  // never allocate slots, so ignoring retired IDs needs no connection-long history.
  const subscriptions = new Map<string | number, Subscription>();
  const owners = new WeakMap<SubscriptionScope, Subscription>();
  let closed = false;

  function open(id: string | number): Subscription {
    const subscription = { id, queue: [] };
    subscriptions.set(id, subscription);
    return subscription;
  }

  function release(subscription: Subscription) {
    if (subscriptions.get(subscription.id) === subscription) subscriptions.delete(subscription.id);
    subscription.queue = [];
    subscription.handler = undefined;
    subscription.loss = undefined;
    subscription.on_disconnect = undefined;
  }

  return {
    acknowledge: (id: string | number, scope: SubscriptionScope) => {
      const subscription = open(id);
      owners.set(scope, subscription);
      if (scope.on_ack) {
        subscription.loss = new AbortController();
        scope.on_ack(id, () => release(subscription), subscription.loss.signal);
      }
    },
    can_unsubscribe: (scope: SubscriptionScope) => {
      const owner = owners.get(scope);
      if (!owner) return false;
      const current = subscriptions.get(owner.id);
      return !current || current === owner;
    },
    /** Handle an incoming message */
    handle: (message: RpcSubscriptionMessage<unknown>) => {
      const subscription = subscriptions.get(message.id);
      if (!subscription) return;

      // If the handler doesn't exist, save it for later
      if (!subscription.handler) {
        subscription.queue.push(message);
        return;
      }

      // Pass the message value on to the handler
      subscription.handler(message.value, message.item);
    },

    /** Register a handler for when new data arrives for a given subscription. */
    register: (
      id: string | number,
      handler: SubscriptionHandler = () => {},
      on_disconnect?: (error: Error) => void,
      scope?: SubscriptionScope,
    ) => {
      const subscription = scope ? owners.get(scope) : (subscriptions.get(id) ?? open(id));
      if (!subscription || subscription.id !== id)
        throw new Error("Subscription ID does not match its acknowledgement");

      // Make sure the handler won't be over written
      if (subscription.handler) {
        console.error(`attempted to subscribe to a subscription multiple times (subscription ID: ${id})`);
        return () => {};
      }

      // Save the handler
      subscription.handler = handler;
      subscription.on_disconnect = on_disconnect;

      // Empty out anything that's currently in the queue
      for (const message of subscription.queue) {
        if (closed) break;
        handler(message.value, message.item);
      }
      subscription.queue = [];
      return () => release(subscription);
    },
    clear: (error?: Error) => {
      closed = true;
      for (const subscription of subscriptions.values()) {
        if (error) subscription.loss?.abort(error);
        if (error && subscription.on_disconnect) {
          const notify = subscription.on_disconnect;
          queueMicrotask(() => notify(error));
        }
        release(subscription);
      }
    },
  };
}
