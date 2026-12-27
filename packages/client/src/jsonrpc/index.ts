import { LosslessNumber, isInteger, isLosslessNumber, parse, stringify } from "lossless-json";

export function encode_request(value: unknown): string {
  const text = stringify(value, (_, item) => {
    if (
      typeof item === "number" &&
      (!Number.isFinite(item) || (Number.isInteger(item) && !Number.isSafeInteger(item)))
    ) {
      throw new TypeError("Expected a finite number; use bigint for unsafe integers");
    }
    if (typeof item === "function" || typeof item === "symbol") {
      throw new TypeError("Expected JSON data");
    }
    if (item && typeof item === "object") {
      const proto = Object.getPrototypeOf(item);
      if (
        isLosslessNumber(item) ||
        typeof (item as { toJSON?: unknown }).toJSON === "function" ||
        (!Array.isArray(item) && proto !== null && Object.getPrototypeOf(proto) !== null)
      ) {
        throw new TypeError("Expected plain JSON data or primitive bigint");
      }
    }
    return item;
  });
  if (text === undefined) throw new TypeError("Expected JSON data");
  return text;
}

// Keep floats distinct until the envelope is checked: even 1.00000000000000001 rounds to 1.
function tokens(text: string): any {
  return parse(text, null, {
    onDuplicateKey: ({ newValue }) => newValue,
    parseNumber(token) {
      if (!isInteger(token)) return new LosslessNumber(token);
      const n = Number(token);
      return Number.isSafeInteger(n) ? n : BigInt(token);
    },
  });
}

function payload(value: any): any {
  if (value instanceof LosslessNumber) {
    const n = Number(value.value);
    if (!Number.isFinite(n)) throw new RangeError("Expected a finite JSON number");
    return n;
  }
  if (value && typeof value === "object") {
    for (const key of Object.keys(value)) value[key] = payload(value[key]);
  }
  return value;
}

export function parse_json(text: string) {
  return payload(tokens(text));
}

export type RpcRequest = {
  jsonrpc: "2.0";
  method: string;
  id: string | number;
  params: unknown;
};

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
  item: boolean;
  id: string | number;
  value: T;
};

export type RpcResponse<T> =
  | { type: "ok"; id: string | number; value: T }
  | { type: "error"; id: string | number; value: RpcError }
  | RpcSubscriptionMessage<T>;

function is_rpc_error(value: any): value is RpcError {
  return Number.isSafeInteger(value?.code) && typeof value?.message === "string";
}

export function parse_error(text: string): RpcError | null {
  const error = tokens(text);
  return is_rpc_error(error) ? payload(error) : null;
}

export function parse_response(text: string, is_ack?: (id: number) => boolean): RpcResponse<unknown> | null {
  try {
    const response = tokens(text);
    if (response?.jsonrpc !== "2.0") return null;

    if ("params" in response && !("id" in response) && "result" in response.params) {
      const { subscription: id, result } = response.params;
      if (typeof id !== "string" && !(Number.isSafeInteger(id) && id >= 0)) return null;
      const item = response.method === "qubit.item";
      if (!item && result && typeof result === "object" && "close_stream" in result) {
        if (
          result.close_stream !== id ||
          !Number.isSafeInteger(result.count) ||
          result.count < 0 ||
          (result.error != null && !is_rpc_error(result.error))
        )
          return null;
      }
      return { type: "message", item, id, value: payload(result) };
    }

    const { id } = response;
    if (typeof id !== "string" && !Number.isSafeInteger(id)) return null;
    if ("result" in response && !("error" in response)) {
      const value = is_ack?.(id) ? response.result : payload(response.result);
      return { type: "ok", id, value };
    }

    if (!("result" in response) && is_rpc_error(response.error)) {
      return { type: "error", id, value: payload(response.error) };
    }
  } catch {
    // The transport handles malformed or uncorrelated replies.
  }
  return null;
}
