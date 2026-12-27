mod codegen;
mod dispatch;
mod error;
mod handler;
mod reflection;
mod router;
mod util;
#[cfg(feature = "workers")]
mod workers;
#[cfg(feature = "workers")]
pub use workers::UnaryRpc;
#[cfg(all(feature = "workers", target_arch = "wasm32", target_os = "unknown"))]
mod worker_socket;
#[cfg(all(feature = "workers", target_arch = "wasm32", target_os = "unknown"))]
pub use worker_socket::{SocketRpc, WorkerSocket};

#[cfg(all(
    target_arch = "wasm32",
    target_os = "unknown",
    not(feature = "workers")
))]
compile_error!("Enable the `workers` feature on wasm32-unknown-unknown");

/// Register the annotated function with its static metadata on Workers.
#[cfg(all(feature = "workers", target_arch = "wasm32", target_os = "unknown"))]
#[macro_export]
macro_rules! worker_handler {
    ($($path:ident)::+) => { ($($path)::+, &$($path)::+::META) };
}

/// Use the native registry for the same router when generating bindings on the host.
#[cfg(all(
    feature = "workers",
    not(all(target_arch = "wasm32", target_os = "unknown"))
))]
#[macro_export]
macro_rules! worker_handler {
    ($path:path) => {
        $path
    };
}

#[cfg(feature = "openrpc")]
pub use qubit_macros::rpc_type;
#[cfg(not(feature = "openrpc"))]
pub use qubit_macros::ts as rpc_type;
pub use qubit_macros::{handler, ts};

/// Register a group of handlers on a new router. With `openrpc`, retain their
/// schemas; without it, registration requires only the usual TypeScript types.
#[cfg(feature = "openrpc")]
#[macro_export]
macro_rules! handlers {
    ($($handler:expr),+ $(,)?) => { $crate::Router::new()$(.openrpc_handler($handler))+ };
}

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

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use dispatch::native::ShutdownGuard;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use handler::plain_input::{FromPlainHttp, Plain};
pub use jsonrpsee::Extensions;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use jsonrpsee::server::ServerHandle;
/// Derive `qubit::ts_rs::TS` with `#[ts(crate = "qubit::ts_rs")]` or use `#[qubit::ts]`.
pub use ts_rs;

#[doc(hidden)]
#[path = "./private.rs"]
pub mod __private;
