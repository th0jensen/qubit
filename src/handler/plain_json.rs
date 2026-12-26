//! Tag string values, never keys, so JSON normalization preserves wide integers.
use std::{
    any::TypeId,
    collections::HashMap,
    io::{self, Write},
};

use jsonrpsee::types::ResponsePayload;
use serde::ser::*;
use serde_json::{ser::Formatter, value::RawValue};
use ts_rs::{Config, TS, TypeVisitor};

#[derive(Clone)]
pub(crate) struct WideIntegers;

#[derive(Clone)]
pub(crate) struct Reply<T>(T, bool);

pub(super) fn encode<T: Clone>(
    payload: ResponsePayload<'static, T>,
    wide: bool,
) -> ResponsePayload<'static, Reply<T>> {
    match payload {
        ResponsePayload::Success(value) => {
            ResponsePayload::success(Reply(value.into_owned(), wide))
        }
        ResponsePayload::Error(error) => ResponsePayload::Error(error),
    }
}

impl<T: Serialize + TS + 'static> Serialize for Reply<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if !self.1 {
            return self.0.serialize(serializer);
        }
        let mut json = Vec::new();
        let mut encoder = serde_json::Serializer::with_formatter(&mut json, WideJson::default());
        let mut types = Bindings::default();
        types.visit::<T>();
        Typed(&self.0, &types)
            .serialize(&mut encoder)
            .map_err(S::Error::custom)?;
        let raw: &RawValue = serde_json::from_slice(&json).map_err(S::Error::custom)?;
        raw.serialize(serializer)
    }
}

#[derive(Default)]
struct WideJson {
    in_key: bool,
}

impl Formatter for WideJson {
    fn begin_object_key<W: ?Sized + Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.in_key = true;
        serde_json::ser::CompactFormatter.begin_object_key(writer, first)
    }
    fn end_object_key<W: ?Sized + Write>(&mut self, _: &mut W) -> io::Result<()> {
        self.in_key = false;
        Ok(())
    }
    fn begin_string<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        writer.write_all(if self.in_key { b"\"" } else { b"\"s" })
    }
    fn write_u128<W: ?Sized + Write>(&mut self, writer: &mut W, n: u128) -> io::Result<()> {
        if self.in_key {
            write!(writer, "{n}")
        } else {
            write!(writer, "\"i{n}\"")
        }
    }
    fn write_i128<W: ?Sized + Write>(&mut self, writer: &mut W, n: i128) -> io::Result<()> {
        if self.in_key {
            write!(writer, "{n}")
        } else {
            write!(writer, "\"i{n}\"")
        }
    }
    // Raw JSON has no binding metadata. Keep it outside the tagged namespace.
    fn write_raw_fragment<W: ?Sized + Write>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        serde_json::to_writer(writer, &format_args!("r{fragment}")).map_err(io::Error::other)
    }
}

// Keep access to each concrete field before Serde erases its type. In particular,
// usize and u64 both call serialize_u64, but only u64 is bigint in ts-rs.
#[derive(Default)]
struct Bindings {
    config: Config,
    wide: HashMap<TypeId, bool>,
}

impl TypeVisitor for Bindings {
    fn visit<T: TS + ?Sized + 'static>(&mut self) {
        let id = TypeId::of::<T>();
        if self.wide.contains_key(&id) {
            return;
        }
        // Box delegates its TS name; a transparent newtype has a named alias.
        let wide = T::name(&self.config) == "bigint"
            || (T::output_path().is_some() && T::inline(&self.config) == "bigint");
        self.wide.insert(id, wide);
        self.wide.insert(TypeId::of::<&T>(), wide);
        T::visit_generics(self);
        T::visit_dependencies(self);
    }
}

struct Typed<'a, T>(T, &'a Bindings);
struct FieldSerializer<'a, S>(S, &'a Bindings, TypeId);

impl<T: ?Sized + Serialize> Serialize for Typed<'_, &T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0
            .serialize(FieldSerializer(serializer, self.1, typeid::of::<T>()))
    }
}

macro_rules! forward {
    ($($method:ident($($arg:ident: $ty:ty),*)),* $(,)?) => {$(
        fn $method(self, $($arg: $ty),*) -> Result<Self::Ok, Self::Error> {
            self.0.$method($($arg),*)
        }
    )*};
}

macro_rules! compound {
    ($($kind:ident: $method:ident($($arg:ident: $ty:ty),*)),* $(,)?) => {$(
        type $kind = Typed<'a, S::$kind>;
        fn $method(self, $($arg: $ty),*) -> Result<Self::$kind, Self::Error> {
            self.0.$method($($arg),*).map(|inner| Typed(inner, self.1))
        }
    )*};
}

impl<'a, S: Serializer> Serializer for FieldSerializer<'a, S> {
    type Ok = S::Ok;
    type Error = S::Error;

    // Route only known fixed-width 64-bit fields through the formatter's wide path.
    fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error> {
        match self.1.wide.get(&self.2) {
            Some(true) => self.0.serialize_i128(v.into()),
            Some(false) => self.0.serialize_i64(v),
            None => Err(S::Error::custom("missing signed integer binding")),
        }
    }
    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
        match self.1.wide.get(&self.2) {
            Some(true) => self.0.serialize_u128(v.into()),
            Some(false) => self.0.serialize_u64(v),
            None => Err(S::Error::custom("missing unsigned integer binding")),
        }
    }
    forward!(
        serialize_bool(v: bool),
        serialize_char(v: char),
        serialize_str(v: &str),
        serialize_bytes(v: &[u8]),
        serialize_i8(v: i8),
        serialize_i16(v: i16),
        serialize_i32(v: i32),
        serialize_i128(v: i128),
        serialize_u8(v: u8),
        serialize_u16(v: u16),
        serialize_u32(v: u32),
        serialize_u128(v: u128),
        serialize_f32(v: f32),
        serialize_f64(v: f64),
        serialize_none(),
        serialize_unit(),
        serialize_unit_struct(name: &'static str),
        serialize_unit_variant(name: &'static str, index: u32, variant: &'static str),
    );
    compound!(
        SerializeSeq: serialize_seq(len: Option<usize>), SerializeTuple: serialize_tuple(len: usize),
        SerializeMap: serialize_map(len: Option<usize>),
        SerializeTupleStruct: serialize_tuple_struct(name: &'static str, len: usize),
        SerializeStruct: serialize_struct(name: &'static str, len: usize),
        SerializeTupleVariant: serialize_tuple_variant(name: &'static str, index: u32, variant: &'static str, len: usize),
        SerializeStructVariant: serialize_struct_variant(name: &'static str, index: u32, variant: &'static str, len: usize),
    );

    fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_some(&Typed(value, self.1))
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        name: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_newtype_struct(name, &Typed(value, self.1))
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        name: &'static str,
        index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        self.0
            .serialize_newtype_variant(name, index, variant, &Typed(value, self.1))
    }
}

macro_rules! fields {
    ($kind:ident, $method:ident $(, $key:ident)?) => {
        impl<S: $kind> $kind for Typed<'_, S> {
            type Ok = S::Ok;
            type Error = S::Error;
            fn $method<T: ?Sized + Serialize>(&mut self, $($key: &'static str,)? value: &T) -> Result<(), Self::Error> {
                self.0.$method($($key,)? &Typed(value, self.1))
            }
            fn end(self) -> Result<Self::Ok, Self::Error> { self.0.end() }
        }
    };
}

fields!(SerializeSeq, serialize_element);
fields!(SerializeTuple, serialize_element);
fields!(SerializeTupleStruct, serialize_field);
fields!(SerializeTupleVariant, serialize_field);
fields!(SerializeStruct, serialize_field, key);
fields!(SerializeStructVariant, serialize_field, key);

impl<S: SerializeMap> SerializeMap for Typed<'_, S> {
    type Ok = S::Ok;
    type Error = S::Error;
    fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<(), Self::Error> {
        self.0.serialize_key(key)
    }
    fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.0.serialize_value(&Typed(value, self.1))
    }
    fn end(self) -> Result<Self::Ok, Self::Error> {
        self.0.end()
    }
}
