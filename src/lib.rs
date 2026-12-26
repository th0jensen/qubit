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

#[cfg(all(
    target_arch = "wasm32",
    target_os = "unknown",
    not(feature = "workers")
))]
compile_error!("Enable the `workers` feature for unary HTTP on wasm32-unknown-unknown");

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

pub use qubit_macros::*;

pub use self::{
    codegen::*,
    error::*,
    handler::{QubitHandler, RegisterableHandler, ctx::FromRequestExtensions},
    router::Router,
};

pub use jsonrpsee::Extensions;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use jsonrpsee::server::ServerHandle;

#[doc(hidden)]
#[path = "./private.rs"]
pub mod __private;
