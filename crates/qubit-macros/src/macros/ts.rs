use proc_macro2::TokenStream;
use quote::quote;
use serde_derive_internals::attr::RenameRule;
use syn::{
    Attribute, Data, DeriveInput, Error, Fields, Meta, Token, ext::IdentExt, parse_quote,
    punctuated::Punctuated, visit::Visit,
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
        Data::Struct(data) => {
            if schema
                && let Fields::Unnamed(fields) = &mut data.fields
                && fields.unnamed.len() == 1
            {
                let field = &mut fields.unnamed[0];
                // Leave explicit wire representations and conditional overrides to schemars.
                if !field
                    .attrs
                    .iter()
                    .any(|a| a.path().is_ident("schemars") || a.path().is_ident("cfg_attr"))
                    && !options(&field.attrs, "serde").any(|m| {
                        ["with", "deserialize_with", "serialize_with", "skip"]
                            .iter()
                            .any(|name| m.path().is_ident(name))
                    })
                {
                    let ty = &field.ty;
                    let field_schema =
                        quote!(::qubit::__private::NewtypeField<Self, #ty>).to_string();
                    field
                        .attrs
                        .push(parse_quote!(#[schemars(with = #field_schema)]));
                }
            }
            let rule = rename_rule(&item.attrs, "rename_all", None);
            prepare_fields(&mut data.fields, schema, false, rule);
        }
        Data::Enum(data) => {
            escape_name(&mut item.attrs, "tag");
            escape_name(&mut item.attrs, "content");
            // Adjacent tags also buffer when the content precedes the tag.
            // A single untagged variant makes Serde buffer the whole enum.
            let buffered = options(&item.attrs, "serde")
                .any(|m| m.path().is_ident("tag") || m.path().is_ident("untagged"))
                || data
                    .variants
                    .iter()
                    .any(|v| options(&v.attrs, "serde").any(|m| m.path().is_ident("untagged")));
            // Serde preserves underscores and acronym boundaries differently
            // from ts-rs. Give ts-rs the final variant spelling directly.
            let rule = rename_rule(&item.attrs, "rename_all", None);
            let fields = rename_rule(&item.attrs, "rename_all_fields", None);
            for variant in &mut data.variants {
                if let Some(rule) = rule
                    && !has_ts_option(&variant.attrs, &["rename", "skip"])
                    && !options(&variant.attrs, "serde").any(|m| m.path().is_ident("rename"))
                {
                    let name = rule.apply_to_variant(&variant.ident.unraw().to_string());
                    variant.attrs.push(parse_quote!(#[ts(rename = #name)]));
                } else {
                    escape_name(&mut variant.attrs, "rename");
                }
                let field_rule = rename_rule(&variant.attrs, "rename_all", fields);
                prepare_fields(&mut variant.fields, schema, buffered, field_rule);
            }
        }
        Data::Union(_) => {}
    }
    // ts-rs forbids `as` on a flattened field and normally drops its type
    // from the dependency graph. Give only the TS derive a wrapped field;
    // Serde, schemars and the application all see the original Rust type.
    let mut reflected = item.clone();
    let mut restore_fields = false;
    let mut wrap = |fields: &mut Fields| {
        for field in fields {
            let has = |name: &str| options(&field.attrs, "serde").any(|m| m.path().is_ident(name));
            if has("flatten") && !has("with") && !has("deserialize_with") && !has("skip") {
                let ty = &field.ty;
                field.ty = parse_quote!(::qubit::__private::Inline<#ty, true, true>);
                restore_fields = true;
            }
        }
    };
    match &mut reflected.data {
        Data::Struct(data) => wrap(&mut data.fields),
        Data::Enum(data) => data.variants.iter_mut().for_each(|v| wrap(&mut v.fields)),
        Data::Union(_) => {}
    }
    // Serde writes the struct name as an extra field but does not read it.
    let tag = serde_string(&item.attrs, "tag").map(|tag| {
        let value =
            serde_string(&item.attrs, "rename").unwrap_or_else(|| item.ident.unraw().to_string());
        (tag, value)
    });
    if let Some((tag, value)) = &tag
        && let Data::Struct(data) = &mut reflected.data
        && let Fields::Named(fields) = &mut data.fields
    {
        // ts-rs uses the declaration name as the discriminator. Give its derive
        // the same literal as schemars, independent of TypeScript renames.
        if !has_ts_option(&item.attrs, &["tag"]) {
            reflected.attrs.retain_mut(|attr| {
                let attrs = std::slice::from_ref(attr);
                if !options(attrs, "serde").any(|m| m.path().is_ident("tag")) {
                    return true;
                }
                let rest = options(attrs, "serde")
                    .filter(|m| !m.path().is_ident("tag"))
                    .collect::<Vec<_>>();
                *attr = parse_quote!(#[serde(#(#rest),*)]);
                !rest.is_empty()
            });
            let literal = serde_json::to_string(value).unwrap();
            let mut field: syn::Field = parse_quote! {
                #[serde(rename = #tag)]
                #[ts(type = #literal)]
                __qubit_struct_tag: &'static str
            };
            escape_name(&mut field.attrs, "rename");
            fields.named.insert(0, field);
        }
        if options(&item.attrs, "serde").any(|m| m.path().is_ident("deny_unknown_fields")) {
            fields.named.push(parse_quote! {
                #[serde(flatten)]
                __qubit_strict_tag: ::qubit::__private::StrictStructTag
            });
        }
        restore_fields = true;
    }
    // Give only the schema derive this required, serialization-only constant.
    let original = quote!(#item);
    let definition = if schema
        && let Some((tag, value)) = tag
        && let Data::Struct(data) = &mut item.data
        && let Fields::Named(fields) = &mut data.fields
    {
        // A container-level default cannot read this synthetic field from Self.
        fields.named.push(parse_quote! {
            #[schemars(skip_deserializing, rename = #tag, default, extend("const" = #value, "default" = #value))]
            __qubit_struct_tag: &'static str
        });
        Some(quote!(#schema_derive #[::qubit::__private::restore_fields(#original)] #item))
    } else if restore_fields {
        Some(quote!(#schema_derive #original))
    } else {
        None
    };
    if let Some(definition) = definition {
        return quote! {
            #[derive(::qubit::__private::CheckTypeScriptNames, #ts_rs_path::TS)]
            #[::qubit::__private::restore_fields(#definition)]
            #reflected
        };
    }
    quote! {
        #[derive(::qubit::__private::CheckTypeScriptNames, #ts_rs_path::TS)]
        #schema_derive
        #original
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

fn serde_string(attrs: &[Attribute], key: &str) -> Option<String> {
    if let Some(Meta::NameValue(option)) = options(attrs, "serde").find(|m| m.path().is_ident(key))
        && let syn::Expr::Lit(expr) = option.value
        && let syn::Lit::Str(name) = expr.lit
    {
        Some(name.value())
    } else {
        None
    }
}

// A variant's own rule takes precedence over the enum's rename_all_fields.
fn rename_rule(attrs: &[Attribute], key: &str, fallback: Option<RenameRule>) -> Option<RenameRule> {
    if has_ts_option(attrs, &[key]) {
        return None;
    }
    serde_rule(attrs, key).or(fallback)
}

fn serde_rule(attrs: &[Attribute], key: &str) -> Option<RenameRule> {
    serde_string(attrs, key).and_then(|rule| RenameRule::from_str(&rule).ok())
}

// ts-rs supplies the surrounding double quotes but interpolates the name
// verbatim. Escape only the TS literal, leaving Serde and schemars untouched.
fn escape_name(attrs: &mut Vec<Attribute>, key: &str) {
    if let Some(name) = serde_string(attrs, key)
        && !has_ts_option(attrs, &[key, "skip"])
    {
        let quoted = serde_json::to_string(&name).unwrap();
        let escaped = &quoted[1..quoted.len() - 1];
        if escaped != name {
            let key = quote::format_ident!("{key}");
            attrs.push(parse_quote!(#[ts(#key = #escaped)]));
        }
    }
}

// ts-rs drops literal overrides from its dependency graph. Keep the same
// presentation but expose the resolved field type, including Rust aliases.
fn retain_number_override(attrs: &mut [Attribute], buffered: bool) {
    for attr in attrs.iter_mut().filter(|a| a.path().is_ident("ts")) {
        let mut args = Vec::new();
        let mut changed = false;
        let parsed = attr.parse_nested_meta(|meta| {
            let path = &meta.path;
            if !meta.input.peek(Token![=]) {
                args.push(quote!(#path));
                return Ok(());
            }
            let value: syn::Expr = meta.value()?.parse()?;
            if path.is_ident("type")
                && let syn::Expr::Lit(expr) = &value
                && let syn::Lit::Str(ty) = &expr.lit
                && matches!(ty.value().trim(), "number" | "bigint")
            {
                let bigint = ty.value().trim() == "bigint";
                let mut wrapper = format!("::qubit::__private::NumberOverride<_, {bigint}>");
                if buffered {
                    wrapper = format!("::qubit::__private::Buffered<{wrapper}>");
                }
                args.push(quote!(as = #wrapper));
                changed = true;
            } else {
                args.push(quote!(#path = #value));
            }
            Ok(())
        });
        if parsed.is_ok() && changed {
            *attr = parse_quote!(#[ts(#(#args),*)]);
        }
    }
}

fn prepare_fields(fields: &mut Fields, schema: bool, buffered: bool, rule: Option<RenameRule>) {
    // Only Rust can resolve an alias to the primitive behind it.
    for field in fields.iter_mut() {
        if schema
            && !["serde", "schemars"].iter().any(|attr| {
                options(&field.attrs, attr).any(|m| {
                    [
                        "with",
                        "schema_with",
                        "transform",
                        "skip",
                        "deserialize_with",
                        "serialize_with",
                    ]
                    .iter()
                    .any(|name| m.path().is_ident(name))
                })
            })
        {
            let ty = &field.ty;
            let attr = if ["serde", "schemars"]
                .iter()
                .any(|attr| options(&field.attrs, attr).any(|m| m.path().is_ident("flatten")))
            {
                let wrapper = quote!(::qubit::__private::FlattenedField<#ty>).to_string();
                parse_quote!(#[schemars(with = #wrapper)])
            } else {
                parse_quote!(#[schemars(transform = ::qubit::__private::map_keys::<#ty>)])
            };
            field.attrs.push(attr);
        }
        if has_ts_option(&field.attrs, &["as", "skip", "flatten"]) {
            continue;
        }
        let buffered = buffered
            && !options(&field.attrs, "serde").any(|m| {
                [
                    "with",
                    "deserialize_with",
                    "flatten",
                    "skip",
                    "skip_deserializing",
                ]
                .iter()
                .any(|name| m.path().is_ident(name))
            });
        let inline = has_ts_option(&field.attrs, &["inline"]);
        if has_ts_option(&field.attrs, &["type"]) {
            if !inline {
                retain_number_override(&mut field.attrs, buffered);
            }
            continue;
        }
        let wrapper = match (inline, buffered) {
            (true, true) => "::qubit::__private::Inline<_, true>",
            (true, false) => "::qubit::__private::Inline<_>",
            (false, true) => "::qubit::__private::Buffered<_>",
            (false, false) => continue,
        };
        field.attrs.push(parse_quote!(#[ts(as = #wrapper)]));
    }
    let Fields::Named(fields) = fields else {
        return;
    };
    for field in &mut fields.named {
        // Serde treats fields as already snake_case, even for names like userID.
        if let Some(rule) = rule
            && !has_ts_option(&field.attrs, &["rename", "skip", "flatten"])
            && !options(&field.attrs, "serde").any(|m| {
                m.path().is_ident("rename")
                    || m.path().is_ident("skip")
                    || m.path().is_ident("flatten")
            })
        {
            let name = rule.apply_to_field(&field.ident.as_ref().unwrap().unraw().to_string());
            field.attrs.push(parse_quote!(#[ts(rename = #name)]));
        } else {
            escape_name(&mut field.attrs, "rename");
        }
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
    // A TS rename cannot disambiguate duplicate JSON properties. Each enum
    // variant has its own record, with a possible variant-level casing rule.
    let mut record = |fields: &Fields, rule: Option<RenameRule>| {
        let Fields::Named(fields) = fields else {
            return;
        };
        let mut names = std::collections::HashMap::new();
        for field in &fields.named {
            if options(&field.attrs, "serde")
                .any(|m| m.path().is_ident("skip") || m.path().is_ident("flatten"))
            {
                continue;
            }
            let ident = field.ident.as_ref().unwrap();
            let name = serde_string(&field.attrs, "rename").unwrap_or_else(|| {
                rule.unwrap_or(RenameRule::None)
                    .apply_to_field(&ident.unraw().to_string())
            });
            if let Some(first) = names.insert(name.clone(), ident.clone()) {
                check.0.push(Error::new_spanned(
                    ident,
                    format!("duplicate Serde field `{name}`: `{first}` and `{ident}` need distinct wire names"),
                ));
            }
        }
    };
    match &input.data {
        Data::Struct(data) => record(&data.fields, serde_rule(&input.attrs, "rename_all")),
        Data::Enum(data) => {
            let fallback = serde_rule(&input.attrs, "rename_all_fields");
            for variant in &data.variants {
                if !options(&variant.attrs, "serde").any(|m| m.path().is_ident("skip")) {
                    record(
                        &variant.fields,
                        serde_rule(&variant.attrs, "rename_all").or(fallback),
                    );
                }
            }
        }
        Data::Union(_) => {}
    }
    check.0.into_iter().map(Error::into_compile_error).collect()
}

#[derive(Default)]
struct BindingCheck(Vec<Error>);

impl<'ast> Visit<'ast> for BindingCheck {
    fn visit_field(&mut self, field: &'ast syn::Field) {
        // Fall back to a syntax check for flatten introduced by cfg_attr
        // after the attribute macro has prepared the resolved field wrappers.
        const NON_STRING_KEYS: &[&str] = &[
            "bool", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128",
            "isize",
        ];
        let serde = options(&field.attrs, "serde").collect::<Vec<_>>();
        let has = |name: &str| serde.iter().any(|m| m.path().is_ident(name));
        if has("flatten")
            && !has("with")
            && !has("deserialize_with")
            && !has("skip")
            && !has("skip_deserializing")
            && let syn::Type::Path(map) = &field.ty
            && let Some(map) = map.path.segments.last()
            && (map.ident == "BTreeMap" || map.ident == "HashMap")
            && let syn::PathArguments::AngleBracketed(args) = &map.arguments
            && let Some(syn::GenericArgument::Type(syn::Type::Path(key))) = args.args.first()
            && let Some(key) = key.path.segments.last()
            && NON_STRING_KEYS.iter().any(|name| key.ident == *name)
        {
            self.0.push(Error::new_spanned(
                key,
                "Serde passes flattened map keys as strings; remove #[serde(flatten)] to nest this map or use String keys",
            ));
        }
        // A conditional output needs an optional input too. ts-rs handles
        // default + skip_serializing_if; Option::is_none is handled above.
        if let Some(skip) = serde
            .iter()
            .find(|m| m.path().is_ident("skip_serializing_if"))
        {
            let message = if field.ident.is_none() || has("flatten") {
                Some(
                    "Qubit can only model conditional omission on named, non-flattened fields; use a named response field instead",
                )
            } else if skips_none(&field.attrs) {
                (!has_ts_option(&field.attrs, &["optional"])).then_some(
                    "Qubit cannot infer omission after attribute expansion; put #[serde(skip_serializing_if = \"Option::is_none\")] directly on the field or add #[ts(optional)] under the same condition",
                )
            } else {
                (!has("default")).then_some(
                    "skip_serializing_if can omit a field required on input; use separate request and response types, or add #[serde(default)] if missing input is valid",
                )
            };
            if let Some(message) = message {
                self.0.push(Error::new_spanned(skip, message));
            }
        }
        syn::visit::visit_field(self, field);
    }

    // ts-rs has one declaration per Rust type for both directions.
    fn visit_attribute(&mut self, attr: &'ast Attribute) {
        if !attr.path().is_ident("serde") {
            return;
        }
        let Ok(options) = attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        else {
            return;
        };
        for option in options {
            if option.path().is_ident("skip_serializing")
                || option.path().is_ident("skip_deserializing")
            {
                self.0.push(Error::new_spanned(
                    option,
                    "Qubit cannot represent a one-way Serde skip in a shared TypeScript type; use separate request and response types or #[serde(skip)] to omit it in both directions",
                ));
            } else if let Meta::List(list) = option
                && ["rename", "rename_all", "rename_all_fields"]
                    .iter()
                    .any(|name| list.path.is_ident(name))
            {
                self.0.push(Error::new_spanned(
                    list,
                    "directional serde renames are not supported in Qubit TypeScript bindings; use separate request and response types with ordinary serde renames",
                ));
            }
        }
    }
}
