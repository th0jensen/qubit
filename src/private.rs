//! Anything required by the macro.

#[cfg(not(target_arch = "wasm32"))]
pub use ::linkme;
pub use ::ts_rs;

#[cfg(feature = "openrpc")]
pub use crate::router::openrpc::{FlattenedField, NewtypeField, map_keys};
#[cfg(feature = "openrpc")]
pub use ::schemars;

#[cfg(not(target_arch = "wasm32"))]
pub use crate::reflection::handler::HANDLER_DEFINITIONS;
pub use crate::reflection::handler::{HandlerKind, HandlerMeta};
