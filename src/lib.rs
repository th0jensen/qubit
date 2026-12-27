mod codegen;
mod dispatch;
mod error;
mod handler;
mod reflection;
mod router;
mod util;
#[cfg(feature = "workers")]
mod workers;

#[cfg(feature = "openrpc")]
pub use qubit_macros::rpc_type;
#[cfg(not(feature = "openrpc"))]
pub use qubit_macros::ts as rpc_type;
pub use qubit_macros::{handler, ts};

/// Register handlers on a new router, retaining schemas when OpenRPC is enabled.
#[cfg(feature = "openrpc")]
#[macro_export]
macro_rules! handlers {
    ($($handler:expr),+ $(,)?) => { $crate::Router::new()$(.openrpc_handler($handler))+ };
}

/// Register handlers on a new router without requiring JSON Schema.
#[cfg(not(feature = "openrpc"))]
#[macro_export]
macro_rules! handlers {
    ($($handler:expr),+ $(,)?) => { $crate::Router::new()$(.handler($handler))+ };
}

pub use self::{
    codegen::*,
    error::*,
    handler::{QubitHandler, RegisterableHandler, ctx::FromRequestExtensions},
    router::Router,
};

#[cfg(not(target_arch = "wasm32"))]
pub use dispatch::native::ShutdownGuard;
#[cfg(target_arch = "wasm32")]
pub use dispatch::worker::{WorkerSocket, WorkerSocketLimits};
pub use jsonrpsee::Extensions;
#[cfg(not(target_arch = "wasm32"))]
pub use jsonrpsee::server::ServerHandle;
#[cfg(feature = "workers")]
pub use router::HandlerInput;
#[cfg(feature = "workers")]
pub use workers::UnaryRpc;

#[cfg(all(target_arch = "wasm32", not(feature = "workers")))]
compile_error!("Enable the `workers` feature for Wasm");

#[doc(hidden)]
#[path = "./private.rs"]
pub mod __private;
