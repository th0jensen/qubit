export const encode_request = JSON.stringify;
export const parse_json = JSON.parse;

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

export function is_rpc_error(value: any): value is RpcError {
  return typeof value?.code === "number" && typeof value?.message === "string";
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

    if ("params" in response && "subscription" in response.params && "result" in response.params) {
      return {
        type: "message",
        item: response.method === "qubit.item",
        id: response.params.subscription,
        value: response.params.result,
      };
    }

    if (typeof response?.id !== "number" && typeof response?.id !== "string" && response?.id !== null) {
      throw new Error("missing `id` field from response");
    }

    if ("result" in response && !("error" in response)) {
      return { type: "ok", id: response.id, value: response.result };
    }

    if ("error" in response && !("result" in response)) {
      if (is_rpc_error(response.error)) {
        // TODO: Validate error.data field when it's decided
        return { type: "error", id: response.id, value: response.error };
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
