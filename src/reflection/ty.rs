//! Anything relating to runtime reflection of type information.

use std::{any::TypeId, fmt::Display};

use ts_rs::{Config, TS};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodegenType(String);

impl CodegenType {
    pub fn from_type_with_definition<T: TS + 'static + ?Sized>() -> (Self, String) {
        let cfg = Config::default();
        (Self(T::ident(&cfg)), T::decl(&cfg))
    }

    pub fn from_type<T: TS + 'static + ?Sized>() -> Self {
        let name = T::name(&Config::default());
        // ts-rs spells pointer-sized integers and floats alike. Keep known scalars
        // narrow, but don't guess which fields of an opaque type might be sizes.
        let scalar = TypeId::of::<T::OptionInnerType>();
        if [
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
            Self(name)
        } else {
            Self(format!("RpcOutput<{name}, true>"))
        }
    }
}

impl Display for CodegenType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
