//! Anything required by the macro.

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use ::linkme;
pub use ::ts_rs;

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use crate::reflection::handler::HANDLER_DEFINITIONS;
pub use crate::reflection::handler::{HandlerKind, HandlerMeta};
