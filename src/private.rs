//! Anything required by the macro.

#[cfg(feature = "openrpc")]
pub use crate::router::openrpc::{FlattenedField, NewtypeField, map_keys};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use ::linkme;
#[cfg(feature = "openrpc")]
pub use ::schemars;
pub use ::ts_rs;
pub use qubit_macros::{CheckTypeScriptNames, restore_fields};

// ts-rs inlines the `as` target. A tuple newtype refers to its field by
// name instead, so generic parameters and named dependencies stay intact.
#[derive(ts_rs::TS)]
pub struct Transparent<T>(pub T);

// ts-rs already emits the output tag. An empty flattened record carries its
// input restriction through named and inline dependencies without adding keys.
pub struct StrictStructTag;

impl ts_rs::TS for StrictStructTag {
    type WithoutGenerics = Self;
    type OptionInnerType = Self;

    fn name(_: &ts_rs::Config) -> String {
        "{  }".into()
    }

    fn inline(cfg: &ts_rs::Config) -> String {
        Self::name(cfg)
    }

    fn inline_flattened(cfg: &ts_rs::Config) -> String {
        Self::name(cfg)
    }

    fn visit_dependencies(visitor: &mut impl ts_rs::TypeVisitor) {
        visitor.visit::<Self>();
    }
}

// Literal overrides can describe foreign fields without a TS implementation.
// The marker's TypeId preserves T without requiring T: TS or exporting it.
pub struct NumberOverride<T: ?Sized, const BIGINT: bool = false>(std::marker::PhantomData<T>);

impl<T: ?Sized, const BIGINT: bool> ts_rs::TS for NumberOverride<T, BIGINT> {
    type WithoutGenerics = NumberOverride<ts_rs::Dummy, BIGINT>;
    type OptionInnerType = Self;

    fn name(_: &ts_rs::Config) -> String {
        if BIGINT { "bigint" } else { "number" }.into()
    }

    fn inline(cfg: &ts_rs::Config) -> String {
        Self::name(cfg)
    }

    fn visit_generics(visitor: &mut impl ts_rs::TypeVisitor)
    where
        Self: 'static,
    {
        // Forward only the wire constraint, without requiring a TS impl for T.
        match crate::codegen::integer128::<T>() {
            Some("u128") => visitor.visit::<u128>(),
            Some("i128") => visitor.visit::<i128>(),
            _ => {}
        }
    }
}

impl<T: ts_rs::IsOption, const BIGINT: bool> ts_rs::IsOption for NumberOverride<T, BIGINT> {
    type Inner = NumberOverride<T::Inner, BIGINT>;
}

// ts-rs visits only transitive dependencies for inline fields. Containers
// report their inner types separately through visit_generics, recursively.
pub struct Inline<T: ?Sized, const BUFFERED: bool = false, const FLATTENED: bool = false>(
    std::marker::PhantomData<T>,
);

// Forward numeric leaves without exporting named types that were inlined.
struct InlineNumbers<'a, V>(&'a mut V);

impl<V: ts_rs::TypeVisitor> ts_rs::TypeVisitor for InlineNumbers<'_, V> {
    fn visit<T: ts_rs::TS + ?Sized + 'static>(&mut self) {
        if T::output_path().is_none()
            && (T::name(&ts_rs::Config::default()) == "number"
                || crate::codegen::integer128::<T>().is_some())
        {
            self.0.visit::<T>();
        }
    }
}

impl<T: ts_rs::TS + ?Sized, const B: bool, const F: bool> ts_rs::TS for Inline<T, B, F> {
    type WithoutGenerics = Inline<T::WithoutGenerics, B, F>;
    type OptionInnerType = Inline<T::OptionInnerType, B, F>;
    const IS_OPTION: bool = T::IS_OPTION;

    fn name(cfg: &ts_rs::Config) -> String {
        T::name(cfg)
    }

    fn inline(cfg: &ts_rs::Config) -> String {
        T::inline(cfg)
    }

    fn inline_flattened(cfg: &ts_rs::Config) -> String {
        // ts-rs inlines both map arguments, but declaration parameters like
        // `T` only have a name. Keep references and visit them below.
        let name = T::name(cfg);
        // Option cannot be flattened by ts-rs. Resolve the present case by
        // name for numeric checks; the TypeScript backend rejects the binding.
        if T::IS_OPTION {
            return format!("({})", name.strip_suffix(" | null").unwrap_or(&name));
        }
        if name.starts_with(crate::codegen::MAP_PREFIX) {
            return format!("({name})");
        }
        T::inline_flattened(cfg)
    }

    fn visit_dependencies(visitor: &mut impl ts_rs::TypeVisitor)
    where
        Self: 'static,
    {
        use ts_rs::TypeVisitor;

        T::visit_dependencies(visitor);
        if B {
            visitor.visit::<Buffered<T, true, F>>();
            if (F && T::IS_OPTION)
                || T::name(&ts_rs::Config::default()).starts_with(crate::codegen::MAP_PREFIX)
            {
                T::visit_generics(visitor);
            }
        }
        let mut numbers = InlineNumbers(visitor);
        numbers.visit::<T>();
        T::visit_generics(&mut numbers);
    }
}

impl<T: ts_rs::IsOption, const B: bool, const F: bool> ts_rs::IsOption for Inline<T, B, F> {
    type Inner = Inline<T::Inner, B, F>;
}

// Mark the start of a buffered subtree without changing its wire type.
pub struct Buffered<T: ?Sized, const INLINE: bool = false, const FLATTENED: bool = false>(
    std::marker::PhantomData<T>,
);

impl<T: ts_rs::TS + ?Sized, const INLINE: bool, const F: bool> ts_rs::TS
    for Buffered<T, INLINE, F>
{
    type WithoutGenerics = Buffered<ts_rs::Dummy, false, F>;
    type OptionInnerType = Buffered<T::OptionInnerType, INLINE, F>;
    const IS_OPTION: bool = T::IS_OPTION;
    const IS_ENUM: bool = T::IS_ENUM;

    fn name(cfg: &ts_rs::Config) -> String {
        if INLINE && !(F && T::IS_OPTION) {
            T::inline(cfg)
        } else {
            T::name(cfg)
        }
    }

    fn inline(cfg: &ts_rs::Config) -> String {
        T::inline(cfg)
    }

    fn visit_generics(visitor: &mut impl ts_rs::TypeVisitor)
    where
        Self: 'static,
    {
        if INLINE {
            Inline::<T>::visit_dependencies(visitor);
        } else {
            visitor.visit::<T>();
            T::visit_generics(visitor);
        }
    }
}

impl<T: ts_rs::IsOption> ts_rs::IsOption for Buffered<T> {
    type Inner = Buffered<T::Inner>;
}

#[cfg(feature = "openrpc")]
pub struct OmittedOption<T>(std::marker::PhantomData<T>);

#[cfg(feature = "openrpc")]
impl<T: schemars::JsonSchema> schemars::JsonSchema for OmittedOption<Option<T>> {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        format!("OmittedOption_{}", T::schema_name()).into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        // None is accepted as null on input, but skipped entirely on output.
        if generator.contract().is_serialize() {
            generator.subschema_for::<T>()
        } else {
            generator.subschema_for::<Option<T>>()
        }
    }
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use crate::reflection::handler::HANDLER_DEFINITIONS;
pub use crate::reflection::handler::{HandlerKind, HandlerMeta};
