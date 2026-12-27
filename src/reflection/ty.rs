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
        numbers.visit::<T>();
        if !numbers.sizes {
            T::visit_generics(&mut numbers);
        }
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

#[derive(Default)]
struct Numbers {
    wide: bool,
    sizes: bool,
}

impl TypeVisitor for Numbers {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        // These ts-rs containers visit all generic arguments recursively. Struct
        // dependencies can omit inline fields, including a usize spelled `number`.
        if [
            TypeId::of::<<Vec<()> as TS>::WithoutGenerics>(),
            TypeId::of::<<((),) as TS>::WithoutGenerics>(),
            TypeId::of::<<HashMap<(), ()> as TS>::WithoutGenerics>(),
        ]
        .contains(&TypeId::of::<T::WithoutGenerics>())
        {
            return;
        }
        let scalar = TypeId::of::<T::OptionInnerType>();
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
        {
            self.sizes = true;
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
