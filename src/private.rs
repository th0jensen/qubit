//! Anything required by the macro.

#[cfg(not(target_arch = "wasm32"))]
pub use ::linkme;
pub use ::ts_rs;

#[cfg(feature = "openrpc")]
pub use ::schemars;

#[cfg(not(target_arch = "wasm32"))]
pub use crate::reflection::handler::HANDLER_DEFINITIONS;
pub use crate::reflection::handler::{HandlerKind, HandlerMeta};
pub use crate::reflection::ty::{Numbers, NumericFields, VisitFields};
pub use inventory;
