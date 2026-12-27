use proc_macro2::TokenStream;
use quote::quote;
use syn::{Attribute, Data, DeriveInput, Fields, Meta, Token, parse_quote, punctuated::Punctuated};

fn options(attrs: &[Attribute], name: &'static str) -> impl Iterator<Item = Meta> {
    attrs
        .iter()
        .filter(move |a| a.path().is_ident(name))
        .filter_map(|a| {
            a.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                .ok()
        })
        .flatten()
}

pub fn rpc_type(attr: TokenStream, mut item: DeriveInput) -> TokenStream {
    match &mut item.data {
        Data::Struct(data) => {
            let mut tag = None;
            let default_name = item.ident.to_string();
            let default_name = default_name.trim_start_matches("r#");
            let mut value: syn::Expr = parse_quote!(#default_name);
            for meta in options(&item.attrs, "serde") {
                match meta {
                    Meta::NameValue(m) if m.path.is_ident("tag") => tag = Some(m.value),
                    Meta::NameValue(m) if m.path.is_ident("rename") => value = m.value,
                    Meta::List(m) if m.path.is_ident("rename") => {
                        if let Ok(names) = m.parse_args_with(
                            Punctuated::<syn::MetaNameValue, Token![,]>::parse_terminated,
                        ) {
                            for name in names.into_iter().filter(|n| n.path.is_ident("serialize")) {
                                value = name.value;
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let Some(tag) = tag {
                item.attrs
                    .push(parse_quote!(#[schemars(extend("x-qubit-output-tag" = {#tag: #value}))]));
            }
            let newtype = matches!(&data.fields, Fields::Unnamed(f) if f.unnamed.len() == 1);
            map_fields(&mut data.fields, newtype);
        }
        Data::Enum(data) => {
            for variant in &mut data.variants {
                map_fields(&mut variant.fields, false);
            }
        }
        Data::Union(_) => {}
    }
    ts(
        attr,
        quote! {
            #[derive(::qubit::__private::schemars::JsonSchema)]
            #[schemars(crate = "::qubit::__private::schemars")]
            #item
        },
    )
}

fn map_fields(fields: &mut Fields, newtype: bool) {
    for field in fields {
        let mut flattened = false;
        if ["serde", "schemars"].iter().any(|name| {
            options(&field.attrs, name).any(|m| {
                flattened |= m.path().is_ident("flatten");
                [
                    "with",
                    "schema_with",
                    "transform",
                    "skip",
                    "deserialize_with",
                    "serialize_with",
                ]
                .iter()
                .any(|key| m.path().is_ident(key))
            })
        }) {
            continue;
        }
        let ty = &field.ty;
        let attr = if newtype {
            let wrapper = quote!(::qubit::__private::NewtypeField<Self, #ty>).to_string();
            parse_quote!(#[schemars(with = #wrapper)])
        } else if flattened {
            let wrapper = quote!(::qubit::__private::FlattenedField<#ty>).to_string();
            parse_quote!(#[schemars(with = #wrapper)])
        } else {
            parse_quote!(#[schemars(transform = ::qubit::__private::map_keys::<#ty>)])
        };
        field.attrs.push(attr);
    }
}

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
        #[derive(#ts_rs_path::TS)]
        #[ts(#attr)]
        #item
    }
}
