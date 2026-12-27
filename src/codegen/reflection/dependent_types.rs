use std::{
    any::TypeId,
    collections::{BTreeMap, BTreeSet},
};

use ts_rs::{Config, TS, TypeVisitor};

use crate::reflection::ty::CodegenType;

pub(crate) const MAP_PREFIX: &str = "{ [key in ";

/// Utility for tracking custom types which other types may depend on.
pub struct DependentTypes {
    /// Tracks all types that have already been analysed, to prevent duplicated types or loops.
    pub visited_types: BTreeSet<TypeId>,
    /// Collection of captured definitions, and the type that they stemmed from.
    pub definitions: BTreeMap<TypeId, (CodegenType, String, &'static str)>,
    /// Global TypeScript helpers referenced by ts-rs, not declarations to export.
    pub builtins: BTreeSet<&'static str>,
    /// Named references hidden by a parameter of their own declaration.
    pub shadowed: BTreeMap<TypeId, String>,
    /// A flattened optional field has no faithful ts-rs declaration.
    pub optional_flatten: Option<String>,
    /// Resolve both generic map declarations and generic aliases used as keys.
    pub concrete_types: Vec<fn() -> (String, String)>,
}

impl DependentTypes {
    /// Create a new instance.
    pub(crate) fn new() -> Self {
        Self {
            visited_types: BTreeSet::new(),
            definitions: BTreeMap::new(),
            builtins: BTreeSet::new(),
            shadowed: BTreeMap::new(),
            optional_flatten: None,
            concrete_types: Vec::new(),
        }
    }
}

impl Default for DependentTypes {
    fn default() -> Self {
        Self::new()
    }
}

/// Utilise [`TS`] to perform the actual type walking, and just track what has and hasn't been
/// visited.
impl TypeVisitor for DependentTypes {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        let type_id = TypeId::of::<T>();
        let type_id_no_generics = TypeId::of::<T::WithoutGenerics>();
        if T::IS_OPTION
            && type_id_no_generics
                == TypeId::of::<crate::__private::Buffered<ts_rs::Dummy, false, true>>()
        {
            self.optional_flatten = Some(T::name(&Config::default()));
            return;
        }

        let visit_dependencies = !self.visited_types.contains(&type_id_no_generics);
        let visit_generics = !self.visited_types.contains(&type_id);

        // Don't bother processing if this type has already been captured.
        if visit_dependencies {
            self.visited_types.insert(type_id_no_generics);

            // Pass the type to the backend, if it's a user type.
            if T::output_path().is_some() {
                let declaration = CodegenType::from_type_with_definition::<T::WithoutGenerics>();
                // Inline fields have no visitor entry. Each distinct named dependency
                // can explain only one use, never every Array in the declaration.
                let arrays = count_references(&declaration.1, "Array<");
                if declaration.0.parameters().next().is_some()
                    || (arrays > 0 && !self.builtins.contains("Array"))
                {
                    // Erase the arguments before visiting: Page<Person> alone
                    // does not mean Page's body references Person by name.
                    let mut named = NamedDependencies::default();
                    T::WithoutGenerics::visit_dependencies(&mut named);
                    if let Some(param) = declaration
                        .0
                        .parameters()
                        .find(|p| named.0.values().any(|s| s == p))
                    {
                        self.shadowed.insert(type_id_no_generics, param.to_owned());
                    }
                    if arrays > named.0.values().filter(|s| s.starts_with("Array<")).count() {
                        self.builtins.insert("Array");
                    }
                }
                // ts-rs emits this exact helper for an empty object, even alongside
                // an unrelated user type named Record.
                if count_references(&declaration.1, "Record<symbol, never>") > 0 {
                    self.builtins.insert("Record");
                }
                self.definitions.insert(type_id_no_generics, declaration);
            } else if type_id_no_generics == TypeId::of::<Vec<ts_rs::Dummy>>()
                || (type_id != type_id_no_generics
                    && T::WithoutGenerics::name(&Config::default()).starts_with("Array<"))
            {
                // Vec, its ts-rs aliases, and fixed arrays above the tuple limit.
                self.builtins.insert("Array");
            }
        }

        if visit_generics {
            self.visited_types.insert(type_id);

            let concrete = type_id != type_id_no_generics && T::output_path().is_some();
            if concrete {
                self.concrete_types.push(|| {
                    let cfg = Config::default();
                    (T::name(&cfg), T::inline(&cfg))
                });
            }
            // Index<T> can contain Key<T>. Its declaration is shared, but
            // each instantiation has a different concrete field dependency.
            if visit_dependencies || concrete {
                T::visit_dependencies(self);
            }
            T::visit_generics(self);
        }
    }
}

#[derive(Default)]
struct NamedDependencies(BTreeMap<TypeId, String>);

impl TypeVisitor for NamedDependencies {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        if T::output_path().is_some() {
            self.0
                .insert(TypeId::of::<T>(), T::name(&Config::default()));
        }
    }
}

// Count type references, not suffixes like MyArray<T>, quoted names or field docs.
pub(crate) fn count_references(text: &str, reference: &str) -> usize {
    if !text.contains(reference) {
        return 0;
    }
    let mut in_identifier = false;
    code_chars(text)
        .filter(|&(index, ch)| {
            let found = !in_identifier && text[index..].starts_with(reference);
            in_identifier = ch.is_alphanumeric() || matches!(ch, '_' | '$' | '.');
            found
        })
        .count()
}

// Skip literal contents and field docs when inspecting ts-rs output.
pub(crate) fn code_chars(text: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let mut chars = text.char_indices().peekable();
    std::iter::from_fn(move || {
        let (index, ch) = chars.next()?;
        if matches!(ch, '"' | '\'' | '`') {
            while let Some((_, c)) = chars.next() {
                if c == '\\' {
                    chars.next();
                } else if c == ch {
                    break;
                }
            }
        } else if ch == '/' && chars.next_if(|(_, c)| *c == '*').is_some() {
            while let Some((_, c)) = chars.next() {
                if c == '*' && chars.next_if(|(_, c)| *c == '/').is_some() {
                    break;
                }
            }
        }
        Some((index, ch))
    })
}

#[cfg(test)]
mod test {
    use std::fmt::Debug;

    use serde::Deserialize;

    use super::*;

    fn assert_set<T: Ord>(set: &BTreeSet<T>, expected: &[T]) {
        assert_eq!(set.len(), expected.len());
        for value in expected {
            assert!(set.contains(value));
        }
    }
    fn assert_map<K: Ord, V: Debug + PartialEq>(set: &BTreeMap<K, V>, expected: &[(K, V)]) {
        assert_eq!(set.len(), expected.len());
        for (key, value) in expected {
            assert_eq!(set.get(key).unwrap(), value);
        }
    }

    #[test]
    fn visit_unit() {
        let mut types = DependentTypes::new();
        types.visit::<()>();
        assert_set(&types.visited_types, &[TypeId::of::<()>()]);
        assert_map(&types.definitions, &[]);
    }

    #[test]
    fn visit_primitive() {
        let mut types = DependentTypes::new();
        types.visit::<u32>();
        assert_set(&types.visited_types, &[TypeId::of::<u32>()]);
        assert_map(&types.definitions, &[]);
    }

    #[test]
    fn custom_ty() {
        #[derive(TS, Clone, Deserialize)]
        struct MyType;

        let mut types = DependentTypes::new();
        types.visit::<MyType>();
        assert_set(&types.visited_types, &[TypeId::of::<MyType>()]);
        assert_map(
            &types.definitions,
            &[(
                TypeId::of::<MyType>(),
                CodegenType::from_type_with_definition::<MyType>(),
            )],
        );
    }

    #[test]
    fn custom_ty_in_generic() {
        #[derive(TS, Clone, Deserialize)]
        struct MyType;

        let mut types = DependentTypes::new();
        types.visit::<Vec<MyType>>();
        assert_set(
            &types.visited_types,
            &[
                TypeId::of::<Vec<MyType>>(),
                TypeId::of::<Vec<ts_rs::Dummy>>(),
                TypeId::of::<MyType>(),
            ],
        );
        assert_map(
            &types.definitions,
            &[(
                TypeId::of::<MyType>(),
                CodegenType::from_type_with_definition::<MyType>(),
            )],
        );
    }

    #[test]
    fn custom_ty_in_option() {
        // NOTE: ts-rs treats `Option` as a special case, and doesn't consider it a part of the
        // generic.

        #[derive(TS, Clone, Deserialize)]
        struct MyType;

        let mut types = DependentTypes::new();
        types.visit::<Option<MyType>>();
        assert_set(
            &types.visited_types,
            &[TypeId::of::<Option<MyType>>(), TypeId::of::<MyType>()],
        );
        assert_map(
            &types.definitions,
            &[(
                TypeId::of::<MyType>(),
                CodegenType::from_type_with_definition::<MyType>(),
            )],
        );
    }

    #[test]
    fn custom_ty_with_generic() {
        #[derive(TS, Clone, Deserialize)]
        struct MyType<T>(T);
        #[derive(TS, Clone, Deserialize)]
        struct MyInnerType;

        let mut types = DependentTypes::new();
        types.visit::<MyType<MyInnerType>>();
        assert_set(
            &types.visited_types,
            &[
                TypeId::of::<MyType<MyInnerType>>(),
                TypeId::of::<MyType<ts_rs::Dummy>>(),
                TypeId::of::<MyInnerType>(),
            ],
        );
        assert_map(
            &types.definitions,
            &[
                (
                    TypeId::of::<MyType<ts_rs::Dummy>>(),
                    CodegenType::from_type_with_definition::<MyType<ts_rs::Dummy>>(),
                ),
                (
                    TypeId::of::<MyInnerType>(),
                    CodegenType::from_type_with_definition::<MyInnerType>(),
                ),
            ],
        );
    }
}
