//! Check floats before serde_json can turn them into null. Only tagged plain
//! HTTP needs binding metadata to distinguish wide integers from numbers.
use std::{
    any::TypeId,
    collections::{HashMap, HashSet},
    io::{self, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use jsonrpsee::{
    MethodCallback, MethodResponse,
    types::{ErrorObjectOwned, ResponsePayload},
};
use serde::ser::*;
use serde_json::{ser::Formatter, value::RawValue};
use ts_rs::{TS, TypeVisitor};

#[derive(Clone, Copy)]
pub(crate) struct PlainHttp {
    pub wide: bool,
}

const NONFINITE: &str = "Cannot serialize a non-finite number as JSON";

#[derive(Clone, Default)]
pub(super) struct NonFinite(Arc<AtomicBool>);

impl NonFinite {
    pub(super) fn error(&self) -> ErrorObjectOwned {
        let code = crate::ErrorCode::InternalError;
        if self.0.load(Ordering::Relaxed) {
            ErrorObjectOwned::owned(code.code(), NONFINITE, None::<()>)
        } else {
            code.into()
        }
    }
}

// jsonrpsee serializes into its bounded writer and masks all Serde errors.
// Carry only our own failure flag across that boundary, never user error text.
pub(super) fn report_nonfinite(callback: &mut MethodCallback) {
    let MethodCallback::Async(call) = callback else {
        unreachable!()
    };
    let inner = call.clone();
    *call = Arc::new(move |id, params, conn, limit, mut ext| {
        let failure = NonFinite::default();
        ext.insert(failure.clone());
        let reply = inner(id.clone(), params, conn, limit, ext);
        Box::pin(async move {
            let mut response = reply.await;
            response.extensions_mut().remove::<NonFinite>();
            if failure.0.load(Ordering::Relaxed) {
                return MethodResponse::error(id, failure.error())
                    .with_extensions(std::mem::take(response.extensions_mut()));
            }
            response
        })
    });
}

#[derive(Clone)]
pub(super) struct Reply<T>(pub T, pub bool, pub NonFinite);

pub(super) fn encode<T: Clone>(
    payload: ResponsePayload<'static, T>,
    wide: bool,
    failure: NonFinite,
) -> ResponsePayload<'static, Reply<T>> {
    match payload {
        ResponsePayload::Success(value) => {
            ResponsePayload::success(Reply(value.into_owned(), wide, failure))
        }
        ResponsePayload::Error(error) => ResponsePayload::Error(error),
    }
}

impl<T: Serialize + TS + 'static> Serialize for Reply<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if !self.1 {
            return Typed(
                &self.0,
                Encoding {
                    wide: None,
                    failure: &self.2,
                },
            )
            .serialize(serializer);
        }
        let mut json = Vec::new();
        let mut encoder = serde_json::Serializer::with_formatter(&mut json, WideJson::default());
        let mut types = Bindings::default();
        types.visit::<T>();
        Typed(
            &self.0,
            Encoding {
                wide: Some(&types),
                failure: &self.2,
            },
        )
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
    // Feature unification can enable serde_json/arbitrary_precision downstream.
    // Number then writes decimal text instead of invoking serialize_{i,u}64.
    fn write_number_str<W: ?Sized + Write>(
        &mut self,
        writer: &mut W,
        value: &str,
    ) -> io::Result<()> {
        // Compare the magnitude JS will see, but never emit the rounded f64.
        if !self.in_key
            && !value
                .parse::<f64>()
                .is_ok_and(|n| n.abs() < (1u64 << 53) as f64)
        {
            return Err(io::Error::other(
                "integer exceeds JavaScript's safe number range",
            ));
        }
        writer.write_all(value.as_bytes())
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

// Ask ts-rs to mark actual large integers. Unlike the text "bigint", this
// marker cannot be confused with an alias or a literal TypeScript override.
const WIDE: &str = "\0wide";

// Only split ts-rs's generated lists. A separator inside an inline record,
// generic, quoted literal or doc comment belongs to that member.
fn members(mut text: &str, separator: char) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        text = text.trim();
        if text.is_empty() {
            return None;
        }
        let mut chars = text.char_indices().peekable();
        let mut depth = 0usize;
        while let Some((i, ch)) = chars.next() {
            match ch {
                '"' | '\'' | '`' => {
                    while let Some((_, c)) = chars.next() {
                        if c == ch {
                            break;
                        }
                        if c == '\\' {
                            chars.next();
                        }
                    }
                }
                '/' if chars.next_if(|(_, c)| *c == '*').is_some() => {
                    while let Some((_, c)) = chars.next() {
                        if c == '*' && chars.next_if(|(_, c)| *c == '/').is_some() {
                            break;
                        }
                    }
                }
                _ if ch == separator && depth == 0 => {
                    let item = &text[..i];
                    text = &text[i + ch.len_utf8()..];
                    return Some(item.trim());
                }
                '{' | '[' | '(' | '<' => depth += 1,
                '}' | ']' | ')' | '>' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        Some(std::mem::take(&mut text))
    })
}

fn record_fields(body: &str) -> impl Iterator<Item = (&str, &str)> {
    let fields = body
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .unwrap_or_default();
    members(fields, ',').filter_map(|field| {
        let field = if field.starts_with("/*") {
            field.split_once("*/")?.1.trim()
        } else {
            field
        };
        let name = members(field, ':').next()?;
        let ty = field[name.len()..].trim_start().strip_prefix(':')?.trim();
        Some((name.trim_end_matches('?'), ty))
    })
}

#[derive(Clone, Default)]
pub(crate) struct Bindings {
    types: HashMap<TypeId, String>,
    aliases: HashMap<String, String>,
    records: HashSet<String>,
}

impl TypeVisitor for Bindings {
    fn visit<T: TS + ?Sized + 'static>(&mut self) {
        let id = TypeId::of::<T>();
        if self.types.contains_key(&id) {
            return;
        }
        let cfg = ts_rs::Config::default().with_large_int(WIDE);
        let name = T::name(&cfg);
        self.types.insert(id, name.clone());
        self.types.insert(TypeId::of::<&T>(), name.clone());
        if T::output_path().is_some() {
            let body = T::inline(&cfg);
            // Serde can erase an enum's active payload type. Its declaration
            // cannot be used as the field list of any one variant.
            if !T::IS_ENUM && body.starts_with("{ ") {
                self.records.insert(name.clone());
            }
            self.aliases
                .entry(name)
                .and_modify(|previous| {
                    if *previous != body {
                        previous.clear();
                    }
                })
                .or_insert(body);
        }
        // Register fields independently. Dependencies may include siblings and
        // omit inline fields, so never propagate their scalar kinds upward.
        T::visit_generics(self);
        T::visit_dependencies(self);
    }
}

impl Bindings {
    // Expand whole aliases and grouped members at one precedence level.
    // Keep intersections intact while selecting union variants, then resolve
    // each selected record the same way for arguments and replies.
    fn expand<'a>(&'a self, mut pending: Vec<&'a str>, separator: char) -> Vec<&'a str> {
        let mut seen = HashSet::new();
        let mut result = Vec::new();
        while let Some(ty) = pending.pop() {
            if !seen.insert(ty) {
                continue;
            }
            for member in members(ty, separator) {
                if let Some(body) = self.aliases.get(member) {
                    pending.push(body);
                } else if let Some(inner) =
                    member.strip_prefix('(').and_then(|s| s.strip_suffix(')'))
                    && members(inner, ')').next() == Some(inner.trim())
                {
                    pending.push(inner.trim());
                } else {
                    result.push(member);
                }
            }
        }
        result
    }

    fn fields<'a>(&'a self, binding: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.expand(vec![binding], '&')
            .into_iter()
            .flat_map(record_fields)
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) fn prepare(&self, id: TypeId, raw: &mut Box<RawValue>) -> Option<()> {
        // The binding `number` loses the distinction between usize and f64.
        // Restore the client's float token after JSON normalization and let
        // the real Rust Deserialize impl decide. Preserve every other token,
        // including unrelated u128 digits.
        let text = raw.get();
        let mut floats = Vec::new();
        self.numeric_tokens(
            vec![&self.types[&id]],
            text,
            &mut |token, destinations| {
                // A direct scalar union is ambiguous even for 7. Distinct
                // object variants can share safe digits, but all must agree
                // before we leave an unsafe integer unmarked.
                let mut wide = !destinations.is_empty();
                for &destination in destinations {
                    let variants = self.expand(vec![destination], '|');
                    let integer = variants.contains(&WIDE) || variants.contains(&"bigint");
                    if integer && variants.contains(&"number") {
                        return None;
                    }
                    wide &= integer;
                }
                if !wide && super::plain_input::unsafe_integer(token) {
                    floats.push(token);
                }
                Some(())
            },
            0,
        )?;
        if !floats.is_empty() {
            // Each borrowed RawValue is a disjoint slice of this argument.
            // Map iteration need not follow source order.
            floats.sort_unstable_by_key(|s| s.as_ptr());
            let mut out = String::with_capacity(text.len() + 2 * floats.len());
            let mut start = 0;
            for token in floats {
                let end = token.as_ptr() as usize - text.as_ptr() as usize + token.len();
                out.push_str(&text[start..end]);
                out.push_str("e0");
                start = end;
            }
            out.push_str(&text[start..]);
            *raw = RawValue::from_string(out).ok()?;
        }
        Some(())
    }

    // A buffered number may be a float even when it arrived as an integer.
    // Exempt only tokens whose selected binding rules out that conversion.
    pub(super) fn buffered_numbers<T: TS + 'static>(raw: &str) -> HashSet<*const u8> {
        let mut types = Self::default();
        types.visit::<T>();
        let mut exact = HashSet::new();
        let (may_narrow, may_float) = crate::codegen::buffered_floats::<T>();
        types.numeric_tokens(
            vec![&types.types[&TypeId::of::<T>()]],
            raw,
            &mut |token, destinations| {
                let variants = types.expand(destinations.to_vec(), '|');
                if !variants.is_empty()
                    && variants.iter().all(|&ty| {
                        ty == WIDE
                            || (ty == "number"
                                && !may_narrow
                                && (!may_float
                                    || !super::plain_input::unsafe_integer(token)
                                    || token
                                        .parse::<f64>()
                                        .is_ok_and(|n| format!("{n:.0}") == token)))
                    })
                {
                    exact.insert(token.as_ptr());
                }
                Some(())
            },
            0,
        );
        exact
    }

    // Walk the JSON, not the declaration. An unknown container must not let
    // unsafe digits through just because its spelling wasn't recognized.
    fn numeric_tokens<'a, 'v>(
        &'a self,
        types: Vec<&'a str>,
        text: &'v str,
        visit: &mut impl FnMut(&'v str, &[&str]) -> Option<()>,
        depth: usize,
    ) -> Option<()> {
        if depth > 128 {
            return None;
        }
        match text.as_bytes()[0] {
            b'{' => {
                let obj: HashMap<String, &RawValue> = serde_json::from_str(text).ok()?;
                let mut rows = Vec::new();
                for variant in self.expand(types, '|') {
                    // Internally tagged newtypes intersect a tag with the
                    // named payload. Select the entire row before its fields.
                    let row: Vec<_> = self.fields(variant).collect();
                    if row.iter().any(|(key, ty)| {
                        ty.starts_with('"')
                            && serde_json::from_str::<String>(ty).is_ok_and(|tag| {
                                obj.get(key.trim_matches('"'))
                                    .and_then(|v| serde_json::from_str::<String>(v.get()).ok())
                                    != Some(tag)
                            })
                    }) {
                        continue;
                    }
                    // A named field shadows a flattened map only in this row.
                    // Another variant's map can still consume the same key.
                    let mut fields = HashMap::<&str, Vec<&str>>::new();
                    let mut dynamic = Vec::new();
                    for (name, ty) in row {
                        if name.starts_with('[') {
                            dynamic.push(ty);
                        } else {
                            fields.entry(name.trim_matches('"')).or_default().push(ty);
                        }
                    }
                    // A numeric map cannot consume a string such as the owner
                    // of an account. Do not discard rows for absent fields:
                    // Serde defaults need not appear in the binding.
                    if !dynamic.is_empty()
                        && dynamic.iter().all(|ty| matches!(*ty, "number" | WIDE))
                        && obj.iter().any(|(key, value)| {
                            !fields.contains_key(key.as_str())
                                && !matches!(value.get().as_bytes()[0], b'-' | b'0'..=b'9')
                        })
                    {
                        continue;
                    }
                    rows.push((fields, dynamic));
                }
                for (key, value) in obj {
                    let child = rows
                        .iter()
                        .flat_map(|(fields, dynamic)| {
                            fields.get(key.as_str()).unwrap_or(dynamic).iter().copied()
                        })
                        .collect();
                    self.numeric_tokens(child, value.get(), visit, depth + 1)?;
                }
            }
            b'[' => {
                let variants = self.expand(types, '|');
                let items: Vec<&RawValue> = serde_json::from_str(text).ok()?;
                for (index, item) in items.into_iter().enumerate() {
                    let child = variants
                        .iter()
                        .filter_map(|ty| {
                            if let Some(inner) =
                                ty.strip_prefix("Array<").and_then(|s| s.strip_suffix('>'))
                            {
                                return Some(inner);
                            }
                            members(ty.strip_prefix('[')?.strip_suffix(']')?, ',').nth(index)
                        })
                        .collect();
                    self.numeric_tokens(child, item.get(), visit, depth + 1)?;
                }
            }
            b'-' | b'0'..=b'9' => visit(text, &types)?,
            _ => {}
        }
        Some(())
    }

    fn record(&self, id: TypeId) -> Option<&str> {
        // Box forwards its inner name. Transparent newtypes add whole aliases.
        let mut name = self.types.get(&id)?;
        for _ in 0..self.aliases.len() {
            let body = self.aliases.get(name)?;
            if self.records.contains(name) {
                return Some(body);
            }
            name = body;
        }
        None
    }

    fn is_wide<E: Error>(&self, id: TypeId, magnitude: u64) -> Result<bool, E> {
        use std::num::{NonZeroIsize, NonZeroUsize};
        // Flattened maps can omit their value type from TS dependencies.
        // Serde still supplies the concrete value type for each entry.
        if [
            TypeId::of::<u64>(),
            TypeId::of::<&u64>(),
            TypeId::of::<i64>(),
            TypeId::of::<&i64>(),
        ]
        .contains(&id)
        {
            return Ok(true);
        }
        // Only a concrete numeric field can authorize bare 64-bit digits.
        if [
            TypeId::of::<usize>(),
            TypeId::of::<&usize>(),
            TypeId::of::<isize>(),
            TypeId::of::<&isize>(),
            TypeId::of::<NonZeroUsize>(),
            TypeId::of::<&NonZeroUsize>(),
            TypeId::of::<NonZeroIsize>(),
            TypeId::of::<&NonZeroIsize>(),
            TypeId::of::<serde_json::Value>(),
            TypeId::of::<&serde_json::Value>(),
            TypeId::of::<serde_json::Number>(),
            TypeId::of::<&serde_json::Number>(),
        ]
        .contains(&id)
        {
            if magnitude >= 1 << 53 {
                return Err(E::custom("integer exceeds JavaScript's safe number range"));
            }
            return Ok(false);
        }
        let mut binding = self
            .types
            .get(&id)
            .ok_or_else(|| E::custom("missing integer binding"))?;
        // Follow only whole aliases, bounded to reject cycles. The integer
        // callback rules out nonnumeric primitives, never an object field.
        for _ in 0..=self.aliases.len() {
            if let Some(body) = self.aliases.get(binding) {
                binding = body;
                continue;
            }
            let mut members = binding.split('|').map(str::trim);
            if members.clone().any(|member| member == WIDE)
                && members.all(|member| matches!(member, WIDE | "string" | "boolean" | "null"))
            {
                return Ok(true);
            }
            break;
        }
        Err(E::custom("ambiguous integer binding"))
    }
}

#[derive(Clone, Copy)]
struct Encoding<'a> {
    wide: Option<&'a Bindings>,
    failure: &'a NonFinite,
}

struct Typed<'a, T>(T, Encoding<'a>);
struct FieldSerializer<'a, S>(S, Encoding<'a>, TypeId);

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
        if let Some(types) = self.1.wide
            && types.is_wide::<S::Error>(self.2, v.unsigned_abs())?
        {
            self.0.serialize_i128(v.into())
        } else {
            self.0.serialize_i64(v)
        }
    }
    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
        if let Some(types) = self.1.wide
            && types.is_wide::<S::Error>(self.2, v)?
        {
            self.0.serialize_u128(v.into())
        } else {
            self.0.serialize_u64(v)
        }
    }
    fn serialize_f32(self, v: f32) -> Result<Self::Ok, Self::Error> {
        self.check_float(v.is_finite())?;
        // Above 2^24 the shortest f32 decimal may name a different integer
        // in JavaScript. Widen exactly so the client can replay that integer.
        if v.abs() >= (1u32 << f32::MANTISSA_DIGITS) as f32 {
            self.0.serialize_f64(v.into())
        } else {
            self.0.serialize_f32(v)
        }
    }
    fn serialize_f64(self, v: f64) -> Result<Self::Ok, Self::Error> {
        self.check_float(v.is_finite())?;
        // Without arbitrary_precision, Number already decoded decimals as f64.
        if self.1.wide.is_some()
            && v.abs() >= (1u64 << 53) as f64
            && [
                TypeId::of::<serde_json::Number>(),
                TypeId::of::<&serde_json::Number>(),
                TypeId::of::<serde_json::Value>(),
                TypeId::of::<&serde_json::Value>(),
            ]
            .contains(&self.2)
        {
            return Err(S::Error::custom(
                "integer exceeds JavaScript's safe number range",
            ));
        }
        self.0.serialize_f64(v)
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
        serialize_none(),
        serialize_unit(),
        serialize_unit_struct(name: &'static str),
        serialize_unit_variant(name: &'static str, index: u32, variant: &'static str),
    );
    compound!(
        SerializeSeq: serialize_seq(len: Option<usize>), SerializeTuple: serialize_tuple(len: usize),
        SerializeTupleStruct: serialize_tuple_struct(name: &'static str, len: usize),
        SerializeTupleVariant: serialize_tuple_variant(name: &'static str, index: u32, variant: &'static str, len: usize),
        SerializeStructVariant: serialize_struct_variant(name: &'static str, index: u32, variant: &'static str, len: usize),
    );

    type SerializeMap = FieldSerializer<'a, S::SerializeMap>;
    fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Ok(FieldSerializer(self.0.serialize_map(len)?, self.1, self.2))
    }

    type SerializeStruct = FieldSerializer<'a, S::SerializeStruct>;
    fn serialize_struct(
        self,
        name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        Ok(FieldSerializer(
            self.0.serialize_struct(name, len)?,
            self.1,
            self.2,
        ))
    }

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
fields!(SerializeStructVariant, serialize_field, key);

impl<S> FieldSerializer<'_, S> {
    fn check_float<E: Error>(&self, finite: bool) -> Result<(), E> {
        if !finite {
            self.1.failure.0.store(true, Ordering::Relaxed);
            return Err(E::custom(NONFINITE));
        }
        Ok(())
    }

    fn check_field<T: ?Sized, E: Error>(&self, key: &str) -> Result<(), E> {
        let Some(types) = self.1.wide else {
            return Ok(());
        };
        let id = typeid::of::<T>();
        if [
            TypeId::of::<u64>(),
            TypeId::of::<i64>(),
            TypeId::of::<u128>(),
            TypeId::of::<i128>(),
        ]
        .contains(&id)
            && let Some(body) = types.record(self.2)
            && types
                .fields(body)
                .any(|(name, ty)| name.trim_matches('"') == key && ty == "number")
        {
            return Err(E::custom("wide integer declared as number"));
        }
        Ok(())
    }
}

impl<S: SerializeStruct> SerializeStruct for FieldSerializer<'_, S> {
    type Ok = S::Ok;
    type Error = S::Error;

    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        self.check_field::<T, S::Error>(key)?;
        self.0.serialize_field(key, &Typed(value, self.1))
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        self.0.end()
    }
}

impl<S: SerializeMap> SerializeMap for FieldSerializer<'_, S> {
    type Ok = S::Ok;
    type Error = S::Error;
    // Serde derives serialize even the non-flattened fields via serialize_entry
    // when a sibling is flattened. Ordinary maps have no record declaration.
    fn serialize_entry<K: ?Sized + Serialize, V: ?Sized + Serialize>(
        &mut self,
        key: &K,
        value: &V,
    ) -> Result<(), Self::Error> {
        if self.1.wide.and_then(|types| types.record(self.2)).is_some()
            && let serde_json::Value::String(name) =
                serde_json::to_value(key).map_err(S::Error::custom)?
        {
            self.check_field::<V, S::Error>(&name)?;
            return self.0.serialize_entry(&name, &Typed(value, self.1));
        }
        self.0.serialize_entry(key, &Typed(value, self.1))
    }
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
