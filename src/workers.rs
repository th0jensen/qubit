use jsonrpsee::{
    MethodResponse,
    types::{ErrorCode, Id},
};

/// Cached unary dispatch table for a Worker's HTTP fetch handler.
#[derive(Clone)]
pub struct UnaryRpc(pub(crate) crate::dispatch::Dispatch);

impl UnaryRpc {
    /// Dispatch one JSON-RPC request with an id. Notifications and batches are unsupported.
    pub async fn call(&self, input: &str) -> String {
        let reply = match serde_json::from_str(input) {
            Ok(call) if input.trim_start().starts_with('{') => self.0.call(call).await,
            Ok(_) => MethodResponse::error(Id::Null, ErrorCode::InvalidRequest),
            Err(e) => {
                let code = if e.is_data() {
                    ErrorCode::InvalidRequest
                } else {
                    ErrorCode::ParseError
                };
                MethodResponse::error(Id::Null, code)
            }
        };
        let success = reply.is_success();
        let (json, notify, _) = reply.into_parts();
        if let Some(n) = notify {
            n.notify(success);
        }
        json.to_string()
    }
}
