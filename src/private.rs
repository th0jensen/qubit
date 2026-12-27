//! Anything required by the macro.

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use ::linkme;
#[cfg(feature = "openrpc")]
pub use ::schemars;
pub use ::ts_rs;
pub use qubit_macros::CheckTypeScriptNames;

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use crate::reflection::handler::HANDLER_DEFINITIONS;
pub use crate::reflection::handler::{HandlerKind, HandlerMeta};
