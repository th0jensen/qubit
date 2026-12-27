use std::{
    any::TypeId,
    collections::{BTreeMap, BTreeSet},
};

use ts_rs::{Config, TS, TypeVisitor};

use crate::reflection::ty::CodegenType;

/// Utility for tracking custom types which other types may depend on.
pub struct DependentTypes {
    /// Tracks all types that have already been analysed, to prevent duplicated types or loops.
    pub visited_types: BTreeSet<TypeId>,
    /// Collection of captured definitions, and the type that they stemmed from.
    pub definitions: BTreeMap<TypeId, (CodegenType, String, &'static str)>,
    /// Global TypeScript helpers referenced by ts-rs, not declarations to export.
    pub builtins: BTreeSet<&'static str>,
}

impl DependentTypes {
    /// Create a new instance.
    pub(crate) fn new() -> Self {
        Self {
            visited_types: BTreeSet::new(),
            definitions: BTreeMap::new(),
            builtins: BTreeSet::new(),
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
                if arrays > 0 && !self.builtins.contains("Array") {
                    let mut named = NamedArrays::default();
                    T::WithoutGenerics::visit_dependencies(&mut named);
                    if arrays > named.0.len() {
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

            // Process dependent types
            T::visit_dependencies(self);
        }

        if visit_generics {
            self.visited_types.insert(type_id);

            // Process all generic typGes.
            T::visit_generics(self);
        }
    }
}

#[derive(Default)]
struct NamedArrays(BTreeSet<TypeId>);

impl TypeVisitor for NamedArrays {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        if T::output_path().is_some() && T::name(&Config::default()).starts_with("Array<") {
            self.0.insert(TypeId::of::<T>());
        }
    }
}

// Count type references, not suffixes like MyArray<T>, quoted names or field docs.
pub(crate) fn count_references(text: &str, reference: &str) -> usize {
    if !text.contains(reference) {
        return 0;
    }
    let mut count = 0;
    let mut chars = text.char_indices().peekable();
    let mut in_identifier = false;
    while let Some((index, ch)) = chars.next() {
        if !in_identifier && text[index..].starts_with(reference) {
            count += 1;
        }
        in_identifier = ch.is_alphanumeric() || matches!(ch, '_' | '$' | '.');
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
    }
    count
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
