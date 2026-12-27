mod codegen;
mod dispatch;
mod error;
mod handler;
mod reflection;
mod router;
mod util;
#[cfg(feature = "workers")]
mod workers;

pub use qubit_macros::*;

pub use self::{
    codegen::*,
    error::*,
    handler::{QubitHandler, RegisterableHandler, ctx::FromRequestExtensions},
    router::Router,
};

#[cfg(not(target_arch = "wasm32"))]
pub use dispatch::native::ShutdownGuard;
#[cfg(target_arch = "wasm32")]
pub use dispatch::worker::WorkerSocket;
pub use jsonrpsee::Extensions;
#[cfg(not(target_arch = "wasm32"))]
pub use jsonrpsee::server::ServerHandle;
#[cfg(feature = "workers")]
pub use workers::UnaryRpc;

#[cfg(all(target_arch = "wasm32", not(feature = "workers")))]
compile_error!("Enable the `workers` feature for Wasm");

#[doc(hidden)]
#[path = "./private.rs"]
pub mod __private;
