use jsonrpsee::{
    IntoResponse,
    types::{ErrorObjectOwned, error::CALL_EXECUTION_FAILED_CODE},
};
use serde::Serialize;
use serde_json::Value;

pub use jsonrpsee::types::error::ErrorCode;

/// Opt a query or mutation into JSON-RPC failures by returning this result.
/// Clients receive `T` on success. Other `Result<T, E>` responses remain data.
///
/// ```rust
/// #[qubit::handler(query)]
/// fn greeting(_ctx: (), name: String) -> qubit::QubitResult<String> {
///     if name.is_empty() {
///         return Err(qubit::QubitError::Public("Name required".into()));
///     }
///     let prefix = std::env::var("GREETING_PREFIX")?; // private on failure
///     Ok(format!("{prefix}, {name}"))
/// }
/// ```
/// `await api.greeting.query("Ada")` yields a `string` or rejects with an RPC error.
pub type QubitResult<T> = Result<T, QubitError>;

/// A unary handler failure. Errors converted with `?` are private by default.
#[derive(Debug)]
pub enum QubitError {
    /// Send this message verbatim. Use only text intended for the client.
    Public(String),
    /// Log the cause on the server and send only the standard internal error.
    Private(Box<dyn std::error::Error + Send + Sync>),
}

impl<E: Into<Box<dyn std::error::Error + Send + Sync>>> From<E> for QubitError {
    fn from(cause: E) -> Self {
        Self::Private(cause.into())
    }
}

impl From<QubitError> for ErrorObjectOwned {
    fn from(error: QubitError) -> Self {
        match error {
            QubitError::Public(message) => {
                Self::owned(CALL_EXECUTION_FAILED_CODE, message, None::<()>)
            }
            QubitError::Private(cause) => {
                tracing::warn!(%cause, "RPC handler failed");
                ErrorCode::InternalError.into()
            }
        }
    }
}

/// An RPC error response. [See documentation](https://www.jsonrpc.org/specification#response_object).
/// for addtional information.
#[derive(Debug, Clone)]
pub struct RpcError {
    /// Error code.
    pub code: ErrorCode,

    /// Message describing error.
    pub message: String,

    /// Optional serialisable data to include with the error.
    pub data: Option<Value>,
}

/// Convert into [`jsonrpsee::types::ErrorObjectOwned`].
impl From<RpcError> for ErrorObjectOwned {
    fn from(rpc_error: RpcError) -> Self {
        Self::from(&rpc_error)
    }
}

/// Convert into [`jsonrpsee::types::ErrorObjectOwned`].
impl From<&RpcError> for ErrorObjectOwned {
    fn from(rpc_error: &RpcError) -> Self {
        Self::owned(
            rpc_error.code.code(),
            &rpc_error.message,
            rpc_error.data.clone(),
        )
    }
}

/// Allow for [`RpcError`] to directly be returned from handlers.
impl IntoResponse for RpcError {
    type Output = <ErrorObjectOwned as IntoResponse>::Output;

    fn into_response(self) -> jsonrpsee::ResponsePayload<'static, Self::Output> {
        ErrorObjectOwned::from(self).into_response()
    }
}

impl Serialize for RpcError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        ErrorObjectOwned::from(self).serialize(serializer)
    }
}
