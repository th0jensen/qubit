//! Anything relating to runtime reflection of type information.

use std::{any::TypeId, collections::HashMap, fmt::Display};

use ts_rs::{Config, TS, TypeVisitor};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodegenType {
    Plain(String),
    RpcOutput { name: String, sizes: bool },
}

impl CodegenType {
    pub fn from_type_with_definition<T: TS + 'static + ?Sized>() -> (Self, String) {
        let cfg = Config::default();
        (Self::Plain(T::ident(&cfg)), T::decl(&cfg))
    }

    pub fn from_type<T: TS + 'static + ?Sized>() -> Self {
        let name = T::name(&Config::default());
        let mut numbers = Numbers::default();
        numbers.field::<T>();
        if numbers.wide || numbers.sizes {
            Self::RpcOutput {
                name,
                sizes: numbers.sizes,
            }
        } else {
            Self::Plain(name)
        }
    }
}

// Unlike TS::visit_dependencies, these callbacks include inline fields.
pub trait VisitFields {
    fn visit_fields(numbers: &mut Numbers);
}

pub struct NumericFields {
    pub id: fn() -> TypeId,
    pub visit: fn(&mut Numbers),
}
inventory::collect!(NumericFields);

#[derive(Default)]
pub struct Numbers {
    wide: bool,
    sizes: bool,
    visited: std::collections::HashSet<TypeId>,
}

impl Numbers {
    // ts-rs visits the inner type independently. Only skip the wrapper itself.
    pub fn transparent<T: 'static>(&mut self) {
        self.visited.insert(TypeId::of::<T>());
    }

    pub fn field<T: TS + 'static + ?Sized>(&mut self) {
        self.visit::<T>();
        if !self.sizes {
            T::visit_generics(self);
        }
    }
}

impl TypeVisitor for Numbers {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        // These ts-rs containers visit all generic arguments recursively.
        if T::IS_OPTION
            || [
                TypeId::of::<<Vec<()> as TS>::WithoutGenerics>(),
                TypeId::of::<<((),) as TS>::WithoutGenerics>(),
                TypeId::of::<<HashMap<(), ()> as TS>::WithoutGenerics>(),
            ]
            .contains(&TypeId::of::<T::WithoutGenerics>())
        {
            return;
        }
        let scalar = TypeId::of::<T>();
        if [
            TypeId::of::<u64>(),
            TypeId::of::<i64>(),
            TypeId::of::<u128>(),
            TypeId::of::<i128>(),
        ]
        .contains(&scalar)
        {
            self.wide = true;
        } else if ![
            TypeId::of::<()>(),
            TypeId::of::<bool>(),
            TypeId::of::<String>(),
            TypeId::of::<str>(),
            TypeId::of::<u8>(),
            TypeId::of::<u16>(),
            TypeId::of::<u32>(),
            TypeId::of::<i8>(),
            TypeId::of::<i16>(),
            TypeId::of::<i32>(),
            TypeId::of::<f32>(),
            TypeId::of::<f64>(),
        ]
        .contains(&scalar)
            && self.visited.insert(scalar)
        {
            if let Some(fields) = inventory::iter::<NumericFields>
                .into_iter()
                .find(|f| (f.id)() == scalar)
            {
                (fields.visit)(self);
            } else {
                self.sizes = true;
            }
        }
    }
}

impl Display for CodegenType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Plain(name) => f.write_str(name),
            Self::RpcOutput { name, sizes: false } => write!(f, "RpcOutput<{name}>"),
            Self::RpcOutput { name, sizes: true } => write!(f, "RpcOutput<{name}, true>"),
        }
    }
}
