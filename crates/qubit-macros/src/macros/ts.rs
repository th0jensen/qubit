use proc_macro2::TokenStream;
use quote::quote;
use syn::{Attribute, DeriveInput, Error, Meta, Token, punctuated::Punctuated, visit::Visit};

pub fn ts(attr: TokenStream, item: TokenStream) -> TokenStream {
    let ts_rs_path = quote!(::qubit::__private::ts_rs);
    let ts_rs_path_str = ts_rs_path.to_string();

    let attr = {
        let crate_attr = quote!(crate = #ts_rs_path_str);

        // Append any user-provided arguments
        if attr.is_empty() {
            crate_attr
        } else {
            quote!(#crate_attr, #attr)
        }
    };

    quote! {
        #[derive(::qubit::__private::CheckTypeScriptNames, #ts_rs_path::TS)]
        #[ts(#attr)]
        #item
    }
}

// A derive sees the active fields and serde attributes after cfg/cfg_attr expansion.
pub fn check_names(input: DeriveInput) -> TokenStream {
    let mut check = DirectionalRenames::default();
    check.visit_derive_input(&input);
    check
        .0
        .map_or_else(TokenStream::new, |err| err.into_compile_error())
}

// ts-rs has one declaration per Rust type and ignores serde's directional rename syntax.
#[derive(Default)]
struct DirectionalRenames(Option<Error>);

impl<'ast> Visit<'ast> for DirectionalRenames {
    fn visit_attribute(&mut self, attr: &'ast Attribute) {
        if !attr.path().is_ident("serde") {
            return;
        }
        let Ok(options) = attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        else {
            return;
        };
        for option in options {
            if let Meta::List(list) = option
                && ["rename", "rename_all", "rename_all_fields"]
                    .iter()
                    .any(|name| list.path.is_ident(name))
            {
                self.0 = Some(Error::new_spanned(
                    list,
                    "directional serde renames are not supported in Qubit TypeScript bindings; use separate request and response types with ordinary serde renames",
                ));
            }
        }
    }
}
