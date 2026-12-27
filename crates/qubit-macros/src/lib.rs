mod macros;

use proc_macro::TokenStream;

#[doc(hidden)]
#[proc_macro_derive(CheckTypeScriptNames, attributes(serde))]
pub fn check_typescript_names(item: TokenStream) -> TokenStream {
    macros::check_names(syn::parse_macro_input!(item as syn::DeriveInput)).into()
}

// Restore the next derive's field list after TS or JsonSchema reads its own view.
#[doc(hidden)]
#[proc_macro_attribute]
pub fn restore_fields(original: TokenStream, _: TokenStream) -> TokenStream {
    original
}

/// Mark a function as a Qubit query, mutation or subscription.
///
/// The macro preserves `fn` and `async fn` as written. Synchronous queries and
/// mutations run inline in the RPC callback, without a dedicated blocking thread.
/// Use an async handler for async I/O. On native Tokio servers, use
/// `tokio::task::spawn_blocking` for blocking operations and await the result.
#[proc_macro_attribute]
pub fn handler(attrs: TokenStream, item: TokenStream) -> TokenStream {
    match macros::handler(attrs.into(), item.into()) {
        Ok(ts) => ts,
        Err(e) => e.into_compile_error(),
    }
    .into()
}

/// Mark a type to be exported to TypeScript.
///
/// See [`ts_rs::TS`](https://docs.rs/ts-rs/12/ts_rs/trait.TS.html) for available attributes.
#[proc_macro_attribute]
pub fn ts(attr: TokenStream, item: TokenStream) -> TokenStream {
    macros::ts(attr.into(), syn::parse_macro_input!(item), false).into()
}

/// Derive TypeScript and serde-aware JSON Schema through Qubit's re-exports.
#[proc_macro_attribute]
pub fn rpc_type(attr: TokenStream, item: TokenStream) -> TokenStream {
    macros::ts(attr.into(), syn::parse_macro_input!(item), true).into()
}
