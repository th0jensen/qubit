use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Attribute, Data, DeriveInput, Error, Fields, Meta, Token, parse_quote, punctuated::Punctuated,
    visit::Visit,
};

pub fn ts(attr: TokenStream, mut item: DeriveInput, schema: bool) -> TokenStream {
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

    let schema_derive = schema.then(|| {
        quote! {
            #[derive(::qubit::__private::schemars::JsonSchema)]
            #[schemars(crate = "::qubit::__private::schemars")]
        }
    });
    item.attrs.insert(0, parse_quote!(#[ts(#attr)]));
    match &mut item.data {
        Data::Struct(data)
            if options(&item.attrs, "serde").any(|m| m.path().is_ident("transparent")) =>
        {
            if data.fields.len() != 1 {
                return Error::new_spanned(
                    &item.ident,
                    "Qubit needs one field for serde(transparent); use a single-field wrapper for the wire value",
                ).into_compile_error();
            }
            // Give named wrappers the same TS behavior as tuple newtypes.
            if matches!(data.fields, Fields::Named(_))
                && !has_ts_option(&item.attrs, &["type", "as"])
            {
                let ty = &data.fields.iter().next().unwrap().ty;
                let inner = quote!(::qubit::__private::Transparent<#ty>).to_string();
                item.attrs.push(parse_quote!(#[ts(as = #inner)]));
            }
        }
        Data::Struct(data) => optional_fields(&mut data.fields, schema),
        Data::Enum(data) => {
            for variant in &mut data.variants {
                optional_fields(&mut variant.fields, schema);
            }
        }
        Data::Union(_) => {}
    }
    quote! {
        #[derive(::qubit::__private::CheckTypeScriptNames, #ts_rs_path::TS)]
        #schema_derive
        #item
    }
}

// ts-rs accepts Rust keywords (`as`, `type`) as option names.
fn has_ts_option(attrs: &[Attribute], names: &[&str]) -> bool {
    attrs.iter().filter(|a| a.path().is_ident("ts")).any(|a| {
        let mut found = false;
        let _ = a.parse_nested_meta(|meta| {
            found |= names.iter().any(|name| meta.path.is_ident(name));
            if meta.input.peek(Token![=]) {
                meta.value()?.parse::<syn::Expr>()?;
            } else if meta.input.peek(syn::token::Paren) {
                meta.input.parse::<proc_macro2::Group>()?;
            }
            Ok(())
        });
        found
    })
}

fn options<'a>(attrs: &'a [Attribute], name: &'a str) -> impl Iterator<Item = Meta> + 'a {
    attrs
        .iter()
        .filter(move |a| a.path().is_ident(name))
        .filter_map(|a| {
            a.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                .ok()
        })
        .flatten()
}

fn skips_none(attrs: &[Attribute]) -> bool {
    options(attrs, "serde").any(|option| {
        if let Meta::NameValue(n) = option
            && n.path.is_ident("skip_serializing_if")
            && let syn::Expr::Lit(expr) = n.value
            && let syn::Lit::Str(path) = expr.lit
        {
            return matches!(
                path.value().trim_start_matches("::"),
                "Option::is_none"
                    | "std::option::Option::is_none"
                    | "core::option::Option::is_none"
            );
        }
        false
    })
}

fn optional_fields(fields: &mut Fields, schema: bool) {
    let Fields::Named(fields) = fields else {
        return;
    };
    for field in &mut fields.named {
        if !skips_none(&field.attrs) {
            continue;
        }
        if !has_ts_option(&field.attrs, &["optional"]) {
            field.attrs.push(parse_quote!(#[ts(optional)]));
        }
        if schema
            && !options(&field.attrs, "schemars")
                .any(|m| m.path().is_ident("with") || m.path().is_ident("schema_with"))
        {
            let ty = &field.ty;
            let wrapper = quote!(::qubit::__private::OmittedOption<#ty>).to_string();
            field
                .attrs
                .push(parse_quote!(#[schemars(default, with = #wrapper)]));
        }
    }
}

// A derive sees the active fields and serde attributes after cfg/cfg_attr expansion.
pub fn check_names(input: DeriveInput) -> TokenStream {
    let mut check = BindingCheck::default();
    check.visit_derive_input(&input);
    check
        .0
        .map_or_else(TokenStream::new, |err| err.into_compile_error())
}

#[derive(Default)]
struct BindingCheck(Option<Error>);

impl<'ast> Visit<'ast> for BindingCheck {
    fn visit_field(&mut self, field: &'ast syn::Field) {
        // Serde buffers flattened entries as strings, bypassing serde_json's
        // map-key deserializer. A nested map still gets normal key coercion.
        const NON_STRING_KEYS: &[&str] = &[
            "bool", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128",
            "isize",
        ];
        if options(&field.attrs, "serde").any(|m| m.path().is_ident("flatten"))
            && !options(&field.attrs, "serde").any(|m| {
                ["with", "deserialize_with", "skip", "skip_deserializing"]
                    .iter()
                    .any(|name| m.path().is_ident(name))
            })
            && let syn::Type::Path(map) = &field.ty
            && let Some(map) = map.path.segments.last()
            && (map.ident == "BTreeMap" || map.ident == "HashMap")
            && let syn::PathArguments::AngleBracketed(args) = &map.arguments
            && let Some(syn::GenericArgument::Type(syn::Type::Path(key))) = args.args.first()
            && let Some(key) = key.path.segments.last()
            && NON_STRING_KEYS.iter().any(|name| key.ident == *name)
        {
            self.0 = Some(Error::new_spanned(
                key,
                "Serde passes flattened map keys as strings; remove #[serde(flatten)] to nest this map or use String keys",
            ));
        }
        if field.ident.is_some()
            && skips_none(&field.attrs)
            && !has_ts_option(&field.attrs, &["optional"])
        {
            self.0 = Some(Error::new_spanned(
                field,
                "Qubit cannot infer omission after attribute expansion; put #[serde(skip_serializing_if = \"Option::is_none\")] directly on the field or add #[ts(optional)] under the same condition",
            ));
        }
        syn::visit::visit_field(self, field);
    }

    // ts-rs has one declaration per Rust type and ignores directional renames.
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
