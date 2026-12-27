//! Anything required by the macro.

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use ::linkme;
#[cfg(feature = "openrpc")]
pub use ::schemars;
pub use ::ts_rs;
pub use qubit_macros::CheckTypeScriptNames;

// ts-rs inlines the `as` target. A tuple newtype refers to its field by
// name instead, so generic parameters and named dependencies stay intact.
#[derive(ts_rs::TS)]
pub struct Transparent<T>(pub T);

// ts-rs visits only transitive dependencies for inline fields. Containers
// report their inner types separately through visit_generics, recursively.
pub struct Inline<T: ?Sized>(std::marker::PhantomData<T>);

// Forward numeric leaves without exporting named types that were inlined.
struct InlineNumbers<'a, V>(&'a mut V);

impl<V: ts_rs::TypeVisitor> ts_rs::TypeVisitor for InlineNumbers<'_, V> {
    fn visit<T: ts_rs::TS + ?Sized + 'static>(&mut self) {
        if T::output_path().is_none() && T::name(&ts_rs::Config::default()) == "number" {
            self.0.visit::<T>();
        }
    }
}

impl<T: ts_rs::TS + ?Sized> ts_rs::TS for Inline<T> {
    type WithoutGenerics = Inline<T::WithoutGenerics>;
    type OptionInnerType = Inline<T::OptionInnerType>;
    const IS_OPTION: bool = T::IS_OPTION;

    fn name(cfg: &ts_rs::Config) -> String {
        T::name(cfg)
    }

    fn inline(cfg: &ts_rs::Config) -> String {
        T::inline(cfg)
    }

    fn visit_dependencies(visitor: &mut impl ts_rs::TypeVisitor)
    where
        Self: 'static,
    {
        use ts_rs::TypeVisitor;

        T::visit_dependencies(visitor);
        let mut numbers = InlineNumbers(visitor);
        numbers.visit::<T>();
        T::visit_generics(&mut numbers);
    }
}

impl<T: ts_rs::IsOption> ts_rs::IsOption for Inline<T> {
    type Inner = Inline<T::Inner>;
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
