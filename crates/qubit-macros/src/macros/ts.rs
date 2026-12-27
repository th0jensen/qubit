use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::{Attribute, Data, DeriveInput, GenericArgument, PathArguments, Type, parse_quote};

pub fn ts(attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut item = match syn::parse2::<DeriveInput>(item) {
        Ok(item) => item,
        Err(err) => return err.into_compile_error(),
    };
    let fields = if attr.is_empty() {
        numeric_fields(&mut item)
    } else {
        None
    };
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
        #fields
    }
}

// ts-rs calls both u32 and usize `number`. Use its wide integer binding for
// size leaves before they lose their position, without changing the Rust type.
fn widen(ty: &mut Type, wrappers: &mut Vec<Type>) {
    match ty {
        Type::Path(t) if t.path.is_ident("usize") => *ty = parse_quote!(::core::primitive::u64),
        Type::Path(t) if t.path.is_ident("isize") => *ty = parse_quote!(::core::primitive::i64),
        Type::Tuple(t) => t.elems.iter_mut().for_each(|t| widen(t, wrappers)),
        Type::Path(t) => {
            let segment = t.path.segments.last_mut().unwrap();
            let PathArguments::AngleBracketed(args) = &mut segment.arguments else {
                return;
            };
            // Cow's lifetime precedes its type argument.
            let Some(GenericArgument::Type(inner)) = args.args.last_mut() else {
                return;
            };
            let wrapper = match segment.ident.to_string().as_str() {
                "Option" | "Vec" => return widen(inner, wrappers),
                "Box" => quote!(::std::boxed::Box),
                "Arc" => quote!(::std::sync::Arc),
                "Rc" => quote!(::std::rc::Rc),
                "Cow" => quote!(::std::borrow::Cow),
                _ => return,
            };
            widen(inner, wrappers);
            // Check the standard wrapper's actual TypeId, not just its spelling.
            wrappers.push(parse_quote!(#wrapper #args));
        }
        _ => {}
    }
}

// Don't require TS on fields the derive may omit, substitute or compile out.
fn opaque(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        let path = a.path();
        path.is_ident("cfg")
            || path.is_ident("cfg_attr")
            || (path.is_ident("ts") && !a.parse_args::<syn::Ident>().is_ok_and(|i| i == "inline"))
            || (path.is_ident("serde")
                && !a
                    .parse_args::<syn::Meta>()
                    .is_ok_and(|m| m.path().is_ident("rename")))
    })
}

fn numeric_fields(item: &mut DeriveInput) -> Option<TokenStream> {
    if !item.generics.params.is_empty() || item.attrs.iter().any(|a| a.path().is_ident("ts")) {
        return None;
    }
    let name = &item.ident;
    let fields: Vec<_> = match &mut item.data {
        Data::Struct(s) => s.fields.iter_mut().collect(),
        Data::Enum(e) if !e.variants.iter().any(|v| opaque(&v.attrs)) => {
            e.variants.iter_mut().flat_map(|v| &mut v.fields).collect()
        }
        _ => return None,
    };
    if fields.iter().any(|f| opaque(&f.attrs)) {
        return None;
    }
    let mut types = Vec::new();
    let mut wrappers = Vec::new();
    for field in fields {
        let mut ty = field.ty.clone();
        widen(&mut ty, &mut wrappers);
        if ty != field.ty {
            let binding = ty.to_token_stream().to_string();
            field.attrs.push(parse_quote!(#[ts(as = #binding)]));
        }
        types.push(ty);
    }
    Some(quote! {
        impl ::qubit::__private::VisitFields for #name {
            fn visit_fields(numbers: &mut ::qubit::__private::Numbers) {
                #(numbers.transparent::<#wrappers>();)*
                #(numbers.field::<#types>();)*
            }
        }
        ::qubit::__private::inventory::submit! {
            ::qubit::__private::NumericFields {
                id: ::core::any::TypeId::of::<#name>,
                visit: <#name as ::qubit::__private::VisitFields>::visit_fields,
            }
        }
    })
}
