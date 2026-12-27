//! Code generation from [`crate::reflection`] primitives.

mod backend;
mod reflection;

use std::{
    any::TypeId,
    collections::{HashMap, HashSet},
    io::Write,
};

use ts_rs::{TS, TypeVisitor};

pub use self::backend::*;
pub(crate) use self::reflection::*;

use crate::{
    RegisterableHandler,
    handler::{marker, response::ResponseValue, ts::TsTypeTuple},
    reflection::{
        handler::{HandlerKind, HandlerMeta},
        ty::CodegenType,
    },
    util::Node,
};

/// Header string to include at the top of every generated file.
const QUBIT_HEADER: &str = include_str!("header.txt");

/// Code generation for Qubit. Collects all required information to pass to a [`Backend`]
/// implementation.
pub struct Codegen {
    /// All custom types that must be declared in the resulting type.
    pub(crate) dependent_types: DependentTypes,
    /// Tree of handlers registered to this codegen instance.
    pub(crate) tree: Node<HandlerCodegen>,
}

impl Codegen {
    /// Create a new instance.
    pub(crate) fn new() -> Self {
        Self {
            dependent_types: DependentTypes::new(),
            tree: Node::new(),
        }
    }

    /// Include `T` and its dependencies even when no handler references them.
    pub fn with_type<T: TS + 'static + ?Sized>(mut self) -> Self {
        if T::output_path().is_some() {
            self.dependent_types.visit::<T>();
        } else {
            // An extra Vec<Item> exports Item, but does not emit a reference to Array.
            T::visit_dependencies(&mut self.dependent_types);
            T::visit_generics(&mut self.dependent_types);
        }
        self
    }

    /// With the provided [`Backend`] generate the type, and write it to [`Write`].
    pub fn generate<W: Write, B: Backend<W>>(
        &self,
        writer: &mut W,
        backend: B,
    ) -> std::io::Result<()> {
        backend.generate(self, writer)
    }

    fn generate_stages<W: Write, B: Backend<W>>(
        &self,
        writer: &mut W,
        backend: &B,
    ) -> std::io::Result<()> {
        backend.validate(self)?;
        backend.begin_with_codegen(writer, self)?;

        for stage in B::STAGES {
            match stage {
                BackendStage::Handler => {
                    let handler_backend = backend.get_handler_backend();
                    handler_backend.begin(writer)?;

                    fn write_node<W: Write, B: Backend<W>>(
                        node: &Node<HandlerCodegen>,
                        root: bool,
                        writer: &mut W,
                        handler_backend: &<B as Backend<W>>::HandlerBackend,
                    ) -> std::io::Result<()> {
                        handler_backend.begin_nested(root, writer)?;

                        // Write out all the handlers.
                        for (key, handler) in &node.items {
                            handler_backend.write_key(key, writer)?;
                            handler_backend.write_handler(handler, writer)?;
                        }

                        // Recurse and write nested nodes.
                        for (key, node) in &node.children {
                            handler_backend.write_key(key, writer)?;
                            write_node::<W, B>(node, false, writer, handler_backend)?;
                        }

                        handler_backend.end_nested(root, writer)?;

                        Ok(())
                    }

                    // Walk tree with recursion.
                    write_node::<W, B>(&self.tree, true, writer, handler_backend)?;

                    handler_backend.end(writer)?;
                }
                BackendStage::Type => {
                    let type_backend = backend.get_type_backend();
                    type_backend.begin(writer)?;

                    // TypeId identifies a definition, but its ordering can change between builds.
                    let mut definitions: Vec<_> =
                        self.dependent_types.definitions.values().collect();
                    definitions.sort_unstable();
                    for (name, definition, _) in definitions {
                        type_backend.write_type(name, definition, writer)?;
                    }

                    type_backend.end(writer)?;
                }
            }
        }

        backend.end(writer)?;

        Ok(())
    }
}

impl Default for Codegen {
    fn default() -> Self {
        Self::new()
    }
}

/// Representation of a handler function, for the purpose of code generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandlerCodegen {
    /// The kind of handler.
    kind: HandlerKind,
    /// Parameter name, TypeScript type and pointer-sized integer hint.
    params: Vec<(&'static str, CodegenType, bool)>,
    /// Return type of the handler.
    return_ty: CodegenType,
    /// ts-rs spells both pointer-sized integers and ordinary floats `number`.
    has_sizes: bool,
    input_error: Option<String>,
}

pub(crate) fn integer128<T: ?Sized + 'static>() -> Option<&'static str> {
    let id = TypeId::of::<T>();
    if id == TypeId::of::<u128>() || id == TypeId::of::<std::num::NonZeroU128>() {
        Some("u128")
    } else if id == TypeId::of::<i128>() || id == TypeId::of::<std::num::NonZeroI128>() {
        Some("i128")
    } else {
        None
    }
}

#[derive(Default)]
struct BufferedInputs {
    // One signature can use the same type directly and inside a buffered field.
    seen: HashSet<(TypeId, bool)>,
    strict_struct_tag: bool,
    buffered: bool,
    wide: Option<&'static str>,
    keys: Vec<String>,
    aliases: HashMap<String, String>,
}

impl BufferedInputs {
    fn error(self) -> Option<String> {
        let key = self.keys.into_iter().find(|key| {
            // Dependencies can arrive in either order. Resolve newtypes only
            // after visiting all inputs, with a bound for recursive aliases.
            let mut ty = key.as_str();
            for _ in 0..self.aliases.len() {
                let Some(inner) = self.aliases.get(ty) else {
                    break;
                };
                ty = inner;
            }
            matches!(ty, "number" | "bigint" | "boolean")
        });
        if let Some(key) = key {
            return Some(format!(
                "Serde cannot decode buffered `{key}` map keys from strings; use String keys, \
                 remove #[serde(flatten)] or use an externally tagged enum"
            ));
        }
        self.wide.map(|ty| format!(
            "Serde cannot decode buffered `{ty}` values, even small ones; remove #[serde(flatten)], \
             use an externally tagged enum or encode the value as a decimal string"
        ))
    }
}

impl TypeVisitor for BufferedInputs {
    fn visit<T: TS + ?Sized + 'static>(&mut self) {
        if TypeId::of::<T>() == TypeId::of::<crate::__private::StrictStructTag>() {
            self.strict_struct_tag = true;
            return;
        }
        let parent = self.buffered;
        let buffered = parent
            || TypeId::of::<T::WithoutGenerics>()
                == TypeId::of::<crate::__private::Buffered<ts_rs::Dummy>>()
            || TypeId::of::<T::WithoutGenerics>()
                == TypeId::of::<crate::__private::Buffered<ts_rs::Dummy, false, true>>();
        if !self.seen.insert((TypeId::of::<T>(), buffered)) {
            return;
        }
        if buffered {
            self.wide = self.wide.or_else(integer128::<T>);
            let cfg = ts_rs::Config::default();
            let body = if T::output_path().is_some() {
                T::inline(&cfg)
            } else {
                T::name(&cfg)
            };
            if body.contains(MAP_PREFIX) {
                for (i, ch) in code_chars(&body) {
                    if ch == '{'
                        && let Some(rest) = body[i..].strip_prefix(MAP_PREFIX)
                        && let Some((key, _)) = rest.split_once(']')
                    {
                        self.keys.push(key.to_owned());
                    }
                }
            } else if T::output_path().is_some() {
                self.aliases.insert(T::name(&cfg), body);
            }
        }
        self.buffered = buffered;
        T::visit_generics(self);
        T::visit_dependencies(self);
        self.buffered = parent;
    }
}

#[derive(Default)]
struct NumericTypes {
    seen: HashSet<TypeId>,
    opaque_number: bool,
    map: bool,
}

#[derive(Default)]
struct NumberFields {
    number: bool,
    map: bool,
}

impl TypeVisitor for NumberFields {
    fn visit<T: TS + ?Sized + 'static>(&mut self) {
        let name = T::name(&ts_rs::Config::default());
        self.number |= name == "number";
        self.map |= name.starts_with(MAP_PREFIX);
    }
}

impl TypeVisitor for NumericTypes {
    fn visit<T: TS + ?Sized + 'static>(&mut self) {
        use crate::__private::NumberOverride;

        if !self.seen.insert(TypeId::of::<T>()) {
            return;
        }
        if TypeId::of::<T::WithoutGenerics>() == TypeId::of::<NumberOverride<ts_rs::Dummy>>() {
            // A literal override needs no TS implementation. Recover the Rust
            // scalar identity, and treat unknown wrappers conservatively even
            // when a sibling has a known width.
            use std::num::*;
            macro_rules! scalar {
                ($($ty:ty),*) => {$(
                    if TypeId::of::<T>() == TypeId::of::<NumberOverride<$ty>>() {
                        self.seen.insert(TypeId::of::<$ty>());
                        return;
                    }
                )*};
            }
            scalar!(f32, f64, usize, isize, NonZeroUsize, NonZeroIsize);
            scalar!(u8, i8, u16, i16, u32, i32);
            scalar!(
                NonZeroU8, NonZeroI8, NonZeroU16, NonZeroI16, NonZeroU32, NonZeroI32
            );
            self.opaque_number = true;
            return;
        }
        let cfg = ts_rs::Config::default();
        if T::output_path().is_some() {
            // ts-rs visits each distinct dependency once, regardless of how
            // many fields use it. Only fall back for missing numeric metadata.
            let declaration = T::inline(&cfg);
            self.map |= declaration.contains(MAP_PREFIX);
            if count_references(&declaration, "number") > 0 {
                let mut fields = NumberFields::default();
                T::visit_dependencies(&mut fields);
                // Flattening can also hide the map value type beside a
                // visible scalar. That scalar cannot explain the map.
                self.opaque_number |=
                    !fields.number || (!fields.map && declaration.contains("]: number"));
            }
        } else {
            self.map |= T::name(&cfg).starts_with(MAP_PREFIX);
        }
        T::visit_generics(self);
        T::visit_dependencies(self);
    }
}

pub(crate) struct BufferedFloats {
    pub narrow: bool,
    pub wide: bool,
    pub allow_decimal: bool,
}

pub(crate) fn buffered_floats<T: TS + 'static>() -> BufferedFloats {
    let mut types = NumericTypes::default();
    types.visit::<T>();
    let narrow = types.opaque_number || types.seen.contains(&TypeId::of::<f32>());
    let wide = types.seen.contains(&TypeId::of::<f64>());
    BufferedFloats {
        narrow,
        wide,
        allow_decimal: wide && !narrow && !types.map && !types.has_sizes(),
    }
}

fn has_sizes<T: TS + ?Sized + 'static>() -> bool {
    let mut types = NumericTypes::default();
    types.visit::<T>();
    types.has_sizes()
}

impl NumericTypes {
    fn has_sizes(&self) -> bool {
        self.opaque_number
            || [
                TypeId::of::<usize>(),
                TypeId::of::<isize>(),
                TypeId::of::<std::num::NonZeroUsize>(),
                TypeId::of::<std::num::NonZeroIsize>(),
                TypeId::of::<serde_json::Number>(),
                TypeId::of::<serde_json::Value>(),
            ]
            .iter()
            .any(|id| self.seen.contains(id))
    }
}

impl HandlerCodegen {
    pub(crate) fn input_error<P: TsTypeTuple, const SHARED: bool>() -> Option<String> {
        let mut inputs = BufferedInputs::default();
        P::visit_tys(&mut inputs);
        if SHARED && inputs.strict_struct_tag {
            return Some("Serde writes the struct tag only on output and deny_unknown_fields rejects it on input; use a separate untagged request struct for TypeScript".into());
        }
        inputs.error()
    }

    pub(crate) fn validate_input(&self, name: &str) -> std::io::Result<()> {
        if let Some(error) = &self.input_error {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{name}: {error}"),
            ));
        }
        Ok(())
    }

    /// Derive code generation information from a handler.
    pub fn from_handler<F, Ctx, MSig, MValue, MReturn>(meta: &HandlerMeta, _handler: &F) -> Self
    where
        F: RegisterableHandler<Ctx, MSig, MValue, MReturn>,
        MValue: marker::ResponseMarker,
        MReturn: marker::HandlerReturnMarker,
    {
        Self::from_signature::<F, Ctx, MSig, MValue, MReturn>(meta)
    }

    pub(crate) fn from_signature<F, Ctx, MSig, MValue, MReturn>(meta: &HandlerMeta) -> Self
    where
        F: RegisterableHandler<Ctx, MSig, MValue, MReturn>,
        MValue: marker::ResponseMarker,
        MReturn: marker::HandlerReturnMarker,
    {
        HandlerCodegen {
            input_error: Self::input_error::<F::Params, true>(),
            kind: meta.callback_kind(MReturn::IS_STREAM),
            params: ParamVisitor::visit::<F::Params>(meta.param_names).unwrap(),
            return_ty: CodegenType::from_type::<<F::Response as ResponseValue<MValue>>::Value>(),
            has_sizes: has_sizes::<<F::Response as ResponseValue<MValue>>::Value>(),
        }
    }
}
