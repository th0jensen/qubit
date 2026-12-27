import { LosslessNumber, compareNumber, isInteger, parse } from "lossless-json";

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
  const { rawJSON } = JSON as JSON & { rawJSON?: (digits: string) => unknown };
  const numbers: string[] = [];
  // Native stringify calls toJSON once with the property key before the replacer,
  // including on arrays. Validate the result, not the original argument.
  const json = JSON.stringify(value, (_, item) => {
    let n = item;
    if (item !== null && typeof item === "object" && !Array.isArray(item)) {
      // The intrinsic valueOf methods check internal slots across realms without
      // invoking user code. Only coerce a real Number, just as stringify does.
      try {
        Number.prototype.valueOf.call(item);
      } catch {
        try {
          n = BigInt.prototype.valueOf.call(item);
        } catch {
          return item;
        }
      }
      if (n === item) n = +item;
    }
    let digits: string;
    if (typeof n === "bigint") digits = String(n);
    else if (typeof n === "number") {
      if (!Number.isFinite(n)) throw new TypeError("RPC number arguments must be finite");
      if (n === 0 && !rawJSON) digits = "0";
      else if (Number.isInteger(n) && !Number.isSafeInteger(n)) digits = n.toExponential();
      else return n;
    } else return n;
    if (rawJSON) return rawJSON(digits);
    numbers.push(digits);
    return 0;
  });
  if (json === undefined) throw new TypeError("RPC arguments must be JSON serializable");
  if (!numbers.length) return json;
  // Older engines lack rawJSON. Replay every zero token in order, including
  // genuine zeros. Skip whole strings and other numbers so user text is inert.
  let index = 0;
  return json.replace(/"(?:[^"\\]|\\.)*"|-?\d[\d.eE+-]*/g, (token) => {
    if (token !== "0") return token;
    const digits = numbers[index++];
    if (digits === undefined) throw new TypeError("Unexpected zero in RPC arguments");
    return digits;
  });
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
  | { type: "ok"; id: string | number; value: T; rounded_result?: true }
  | { type: "error"; id: string | number | null; value: RpcError }
  | RpcSubscriptionMessage<T>;

// A field can be application data or a protocol integer depending on its envelope.
// Remember only fractions that Number rounded to a safe integer, without decorating user objects.
const rounded_fields = new Map(
  ["id", "code", "subscription", "result", "close_stream", "count"].map((key) => [key, new WeakSet<object>()] as const),
);

export function parse_json(text: string): unknown {
  return parse(
    text,
    function (this: object, key, value) {
      if (!(value instanceof LosslessNumber)) return value;
      rounded_fields.get(key)?.add(this);
      return Number(value.value);
    },
    {
      parseNumber(token) {
        const value = Number(token);
        // Decimal and exponent notation denote floats, even when the value is integral.
        if (isInteger(token)) return Number.isSafeInteger(value) ? value : BigInt(token);
        if (Number.isSafeInteger(value) && compareNumber(token, String(value)) !== 0) return new LosslessNumber(token);
        return value;
      },
      // Match JSON.parse when a peer repeats an object key.
      onDuplicateKey: ({ newValue }) => newValue,
    },
  );
}

export function is_rpc_error(error: any): error is RpcError {
  return (
    Number.isSafeInteger(error?.code) && !rounded_fields.get("code")?.has(error) && typeof error.message === "string"
  );
}

export function is_subscription_id(id: unknown): id is string | number {
  return typeof id === "string" || (typeof id === "number" && Number.isSafeInteger(id) && id >= 0);
}

export function parse_response<T>(response: any): RpcResponse<T> | "ignored-notification" | null {
  try {
    if (typeof response === "string") {
      // biome-ignore lint/style/noParameterAssign: rust-pilled
      response = parse_json(response);
    }

    if (response && typeof response === "object" && ("params" in response || "method" in response)) {
      if ("id" in response || "result" in response || "error" in response) {
        throw new Error("mixed RPC reply and notification fields");
      }
      const { method, params } = response;
      const item = method === "qubit.item";
      if (
        response.jsonrpc !== "2.0" ||
        typeof method !== "string" ||
        (!item && !method.endsWith("_notif")) ||
        !params ||
        typeof params !== "object" ||
        Array.isArray(params) ||
        !("result" in params) ||
        !is_subscription_id(params.subscription) ||
        rounded_fields.get("subscription")?.has(params)
      ) {
        return "ignored-notification";
      }
      if (!item && params.result?.close_stream === params.subscription) {
        if (
          rounded_fields.get("close_stream")?.has(params.result) ||
          rounded_fields.get("count")?.has(params.result) ||
          (params.result.error && !is_rpc_error(params.result.error))
        )
          return "ignored-notification";
      }
      return { type: "message", id: params.subscription, value: params.result, item };
    }

    if (response?.jsonrpc !== "2.0") {
      throw new Error("invalid value for `jsonrpc`");
    }

    if (
      typeof response.id === "number" &&
      (!Number.isSafeInteger(response.id) || rounded_fields.get("id")?.has(response))
    ) {
      throw new Error("invalid numeric response ID");
    }
    if ("result" in response && !("error" in response)) {
      if (typeof response.id !== "number" && typeof response.id !== "string") throw new Error("missing response ID");
      if (rounded_fields.get("result")?.has(response))
        return { type: "ok", id: response.id, value: response.result, rounded_result: true };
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
