mod codegen;
mod dispatch;
mod error;
mod handler;
mod reflection;
mod router;
mod util;

pub use qubit_macros::*;

pub use self::{
    codegen::*,
    error::*,
    handler::{QubitHandler, RegisterableHandler, ctx::FromRequestExtensions},
    router::Router,
};

pub use dispatch::native::ShutdownGuard;
pub use jsonrpsee::{Extensions, server::ServerHandle};

#[doc(hidden)]
#[path = "./private.rs"]
pub mod __private;
