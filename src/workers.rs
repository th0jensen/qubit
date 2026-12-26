use jsonrpsee::{
    MethodResponse, Methods,
    types::{ErrorCode, Id},
};

/// Cached unary dispatch table for a Worker's HTTP fetch handler.
#[derive(Clone)]
pub struct UnaryRpc(pub(crate) Methods);

impl UnaryRpc {
    /// Dispatch one JSON-RPC request with an id. Notifications and batches are unsupported.
    pub async fn call(&self, input: &str) -> String {
        match self.0.raw_json_request(input, 1).await {
            Ok((reply, _)) => reply.get().to_owned(),
            Err(e) => {
                let code = if e.is_data() {
                    ErrorCode::InvalidRequest
                } else {
                    ErrorCode::ParseError
                };
                MethodResponse::error(Id::Null, code)
                    .into_json()
                    .to_string()
            }
        }
    }
}
