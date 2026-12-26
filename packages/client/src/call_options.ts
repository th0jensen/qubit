const signal_key = Symbol.for("@qubit-rs/client/call-signal");

type SignalOption = { readonly [signal_key]: AbortSignal };
export type RpcCall<Args extends unknown[], Return> = {
  (...args: [...Args, SignalOption]): Promise<Return>;
  (...args: Args): Promise<Return>;
};

/** Add cancellation to one query or mutation without changing its RPC arguments. */
export function with_signal(signal: AbortSignal): SignalOption {
  return { [signal_key]: signal };
}

export function take_signal(args: unknown[]): AbortSignal | undefined {
  const last = args.at(-1);
  if (last && typeof last === "object" && signal_key in last) {
    args.pop();
    return last[signal_key] as AbortSignal;
  }
}
