import { isInteger, parse, stringify } from "lossless-json";

// Local routing metadata survives object spread in decorators but never enters JSON.
export const subscription_rpc = Symbol.for("@qubit-rs/client/subscription-rpc");
export type SubscriptionScope = {
  owner?: WebSocket;
  stopping?: boolean;
  setup_signal?: AbortSignal;
  on_ack?: (id: string | number, release: () => void, loss?: AbortSignal) => void;
};

export type RpcRequest = {
  [subscription_rpc]?: SubscriptionScope;
  jsonrpc: "2.0";
  method: string;
  id: string | number;
  params: unknown;
};

// Emit bigint digits directly. Unsafe JS numbers must stay on Serde's float
// path, so an already rounded number cannot be mistaken for an exact integer.
export function encode_request(value: unknown): string {
  const json = stringify(value, null, undefined, [
    {
      test: (value) => typeof value === "number" || value instanceof Number,
      stringify: (value) => {
        const n = typeof value === "number" ? value : Number.prototype.valueOf.call(value);
        // The default encoder turns nonfinite numbers into null, which can clear an optional field.
        if (!Number.isFinite(n)) throw new TypeError("RPC number arguments must be finite");
        return Number.isInteger(n) && !Number.isSafeInteger(n) ? n.toExponential() : String(n);
      },
    },
  ]);
  if (json === undefined) throw new TypeError("RPC arguments must be JSON serializable");
  return json;
}

export function create_payload(id: string | number, method: string, params: any): RpcRequest {
  return {
    jsonrpc: "2.0",
    method,
    id,
    params,
  };
}

/**
 * A JSONRPC-2.0 error.
 */
export type RpcError = {
  code: number;
  message: string;
  data: any;
};

/**
 * An incoming message for a specific subscription
 */
export type RpcSubscriptionMessage<T> = {
  type: "message";
  id: string | number;
  value: T;
  item?: boolean;
};

export type RpcResponse<T> =
  | { type: "ok"; id: string | number; value: T }
  | { type: "error"; id: string | number | null; value: RpcError }
  | RpcSubscriptionMessage<T>;

export function parse_json(text: string): unknown {
  return parse(text, null, {
    parseNumber(token) {
      const value = Number(token);
      // Decimal and exponent notation denote floats, even when the value is integral.
      return !Number.isSafeInteger(value) && isInteger(token) ? BigInt(token) : value;
    },
    // Match JSON.parse when a peer repeats an object key.
    onDuplicateKey: ({ newValue }) => newValue,
  });
}

export function is_rpc_error(error: any): error is RpcError {
  return typeof error?.code === "number" && typeof error.message === "string";
}

export function parse_response<T>(response: any): RpcResponse<T> | null {
  try {
    if (typeof response === "string") {
      // biome-ignore lint/style/noParameterAssign: rust-pilled
      response = parse_json(response);
    }

    if (response?.jsonrpc !== "2.0") {
      throw new Error("invalid value for `jsonrpc`");
    }

    if (
      ("params" in response || "method" in response) &&
      ("id" in response || "result" in response || "error" in response)
    ) {
      throw new Error("mixed RPC reply and notification fields");
    }

    if ("params" in response && "subscription" in response.params && "result" in response.params) {
      return {
        type: "message",
        id: response.params.subscription,
        value: response.params.result,
        item: response.method === "qubit.item",
      };
    }

    if ("result" in response && !("error" in response)) {
      if (typeof response.id !== "number" && typeof response.id !== "string") throw new Error("missing response ID");
      return { type: "ok", id: response.id, value: response.result };
    }

    if ("error" in response && !("result" in response)) {
      if (is_rpc_error(response.error)) {
        // TODO: Validate error.data field when it's decided
        const id = typeof response.id === "number" || typeof response.id === "string" ? response.id : null;
        return { type: "error", id, value: response.error };
      }
      throw new Error("malformed error object in response");
    }

    throw new Error("invalid response object");
  } catch (e) {
    console.error("Error encountered whilst parsing response");
    console.error(e);

    return null;
  }
}
