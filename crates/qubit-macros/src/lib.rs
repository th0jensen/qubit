mod macros;

use proc_macro::TokenStream;

#[doc(hidden)]
#[proc_macro_derive(CheckTypeScriptNames, attributes(serde))]
pub fn check_typescript_names(item: TokenStream) -> TokenStream {
    macros::check_names(syn::parse_macro_input!(item as syn::DeriveInput)).into()
}

/// See [`qubit::builder::handler`] for more information.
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
/// See [`ts_rs::TS`] for available attributes.
#[proc_macro_attribute]
pub fn ts(attr: TokenStream, item: TokenStream) -> TokenStream {
    macros::ts(attr.into(), item.into()).into()
}

/// Derive TypeScript and serde-aware JSON Schema through Qubit's re-exports.
#[proc_macro_attribute]
pub fn rpc_type(attr: TokenStream, item: TokenStream) -> TokenStream {
    let item = proc_macro2::TokenStream::from(item);
    macros::ts(
        attr.into(),
        quote::quote! {
            #[derive(::qubit::__private::schemars::JsonSchema)]
            #[schemars(crate = "::qubit::__private::schemars")]
            #item
        },
    )
    .into()
}
