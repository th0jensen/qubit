const signal_tag = "@qubit-rs/client/call-signal";

// A well-known symbol has the same type in ESM and CommonJS and cannot collide with a JSON field.
export type SignalOption = { readonly [Symbol.toStringTag]: typeof signal_tag; readonly signal: AbortSignal };

/** Add cancellation to one query or mutation without changing its RPC arguments. */
export function with_signal(signal: AbortSignal): SignalOption {
  return { [Symbol.toStringTag]: signal_tag, signal };
}

export function take_signal(args: unknown[]): AbortSignal | undefined {
  const last = args.at(-1);
  if (last && typeof last === "object" && Symbol.toStringTag in last && last[Symbol.toStringTag] === signal_tag) {
    args.pop();
    return (last as SignalOption).signal;
  }
}
