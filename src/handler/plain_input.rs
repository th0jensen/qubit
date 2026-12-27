//! Keep Serde's typed numeric calls intact. With arbitrary precision, a number
//! passed to deserialize_any can instead look like a one-entry string map.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use std::marker::PhantomData;
use std::{
    cell::{OnceCell, RefCell},
    fmt,
};

use serde::{
    Deserialize, Deserializer,
    de::{self, DeserializeSeed, EnumAccess, MapAccess, SeqAccess, VariantAccess, Visitor},
};
use serde_json::{Number, Value, value::RawValue};
use ts_rs::TS;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use ts_rs::{Config, TypeVisitor};

/// Decode a [`Plain`] argument from its JSON token, before Serde buffers variants.
/// Select the variant by token shape or discriminator, then deserialize its
/// concrete fields. Return an error for ambiguous or invalid input (HTTP 400).
/// The typed client may have restored a float exponent on large JS numbers.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub trait FromPlainHttp: Sized {
    fn from_plain_http(raw: &RawValue) -> serde_json::Result<Self>;
}

/// Use [`FromPlainHttp`] for this handler argument on plain HTTP only.
/// JSON-RPC uses `T`'s normal Deserialize implementation. The TypeScript
/// argument and the JSON wire shape are the same as for `T`.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[cfg_attr(
    feature = "openrpc",
    derive(schemars::JsonSchema),
    schemars(transparent)
)]
pub struct Plain<T>(pub T);

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
impl<T: TS + 'static> TS for Plain<T> {
    type WithoutGenerics = Self;
    type OptionInnerType = Self;
    fn name(cfg: &Config) -> String {
        T::name(cfg)
    }
    fn inline(cfg: &Config) -> String {
        T::inline(cfg)
    }
    fn visit_dependencies(v: &mut impl TypeVisitor) {
        T::visit_dependencies(v)
    }
    fn visit_generics(v: &mut impl TypeVisitor) {
        T::visit_generics(v);
        v.visit::<T>();
    }
}

const PLAIN: &str = "$qubit::Plain";

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
impl<'de, T: FromPlainHttp + Deserialize<'de>> Deserialize<'de> for Plain<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Input<T>(PhantomData<T>);
        impl<'de, T: FromPlainHttp + Deserialize<'de>> Visitor<'de> for Input<T> {
            type Value = Plain<T>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a plain HTTP argument")
            }
            fn visit_newtype_struct<D: Deserializer<'de>>(
                self,
                d: D,
            ) -> Result<Self::Value, D::Error> {
                T::deserialize(d).map(Plain)
            }
            fn visit_borrowed_str<E: de::Error>(self, s: &'de str) -> Result<Self::Value, E> {
                serde_json::from_str(s)
                    .and_then(T::from_plain_http)
                    .map(Plain)
                    .map_err(E::custom)
            }
        }
        d.deserialize_newtype_struct(PLAIN, Input(PhantomData))
    }
}

pub(super) struct Argument<T, const PLAIN_HTTP: bool>(pub T);

// A valid RawValue can still be only partly consumed: serde_json's 128-bit
// integer readers stop at the first decimal point or exponent.
fn decode_token<'de, T>(
    raw: &'de str,
    decode: impl FnOnce(
        &mut serde_json::Deserializer<serde_json::de::StrRead<'de>>,
    ) -> serde_json::Result<T>,
) -> serde_json::Result<T> {
    let mut decoder = serde_json::Deserializer::from_str(raw);
    let value = decode(&mut decoder)?;
    decoder.end()?;
    Ok(value)
}

impl<'de, T: Deserialize<'de> + TS + 'static, const PLAIN_HTTP: bool> Deserialize<'de>
    for Argument<T, PLAIN_HTTP>
{
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = <&RawValue>::deserialize(d)?.get();
        let floats = OnceCell::new();
        let widths = || floats.get_or_init(crate::codegen::buffered_floats::<T>);
        let candidates = RefCell::new(Vec::new());
        let mode = Mode {
            plain: PLAIN_HTTP,
            private_keys: raw.contains("\"$") || raw.contains("\"\\u0024"),
            depth: 0,
            probe: None,
            allow_decimal: &|| widths().allow_decimal,
            check: &|token, value| {
                let widths = widths();
                if !widths.narrow
                    && (!widths.wide || !unsafe_integer(token) || format!("{value:.0}") == token)
                {
                    return true;
                }
                // Already a float: no integer destination could accept it.
                if token.contains(['.', 'e', 'E']) {
                    return false;
                }
                candidates.borrow_mut().push(token.as_ptr());
                true
            },
        };
        let decode = |mode| decode_token(raw, |d| T::deserialize(Guard(d, mode)));
        let argument = decode(mode).map_err(de::Error::custom)?;
        // Serde accepts aliases and positional records that TS does not expose.
        // Replay one suspect integer at a time as a float: integer destinations
        // reject that representation, whereas any viable float path accepts it.
        // Changing multiple tokens together could mask a lossy field behind a
        // required integer. Bound the total work for adversarial mixed arrays.
        let candidates = candidates.borrow();
        if candidates.len().saturating_mul(raw.len()) > 16 * 1024 * 1024 {
            return Err(de::Error::custom("too many ambiguous buffered numbers"));
        }
        for &token in candidates.iter() {
            if decode(Mode {
                probe: Some(token),
                ..mode
            })
            .is_ok()
            {
                return Err(de::Error::custom("lossy buffered integer"));
            }
        }
        Ok(Self(argument))
    }
}

// Follow Serde's actual destination, including generic fields, rather than
// inferring it from TS (Number and f64 both export as `number`). The counter
// bounds nested deserialize_any calls that start a fresh JSON parser.
#[derive(Clone, Copy)]
struct Mode<'a> {
    plain: bool,
    private_keys: bool,
    depth: u8,
    probe: Option<*const u8>,
    allow_decimal: &'a dyn Fn() -> bool,
    check: &'a dyn Fn(&str, f64) -> bool,
}

pub(super) fn unsafe_integer(token: &str) -> bool {
    !token.contains(['.', 'e', 'E'])
        && !token
            .parse::<i64>()
            .is_ok_and(|n| n.unsigned_abs() < 1 << 53)
}

impl Mode<'_> {
    // Serde can strip an enum tag or flatten fields before Value classifies
    // the first remaining key. Check decoded wire keys, never synthetic maps
    // from genuine RawValue or arbitrary-precision number tokens.
    fn checked_map<'de, V: Visitor<'de>, E: de::Error>(
        self,
        raw: &'de str,
        v: V,
    ) -> Result<V::Value, E> {
        if self.depth >= 127 {
            return Err(E::custom("recursion limit exceeded"));
        }
        let keys: std::collections::HashMap<String, de::IgnoredAny> =
            serde_json::from_str(raw).map_err(E::custom)?;
        if keys.contains_key("$serde_json::private::RawValue")
            || Number::from_u128(u128::MAX).is_some()
                && keys.contains_key("$serde_json::private::Number")
        {
            return Err(E::custom("reserved serde_json object key"));
        }
        let mode = Mode {
            depth: self.depth + 1,
            ..self
        };
        decode_token(raw, |d| d.deserialize_map(Guard(v, mode))).map_err(E::custom)
    }

    // Bindings::prepare appends e0 so unsafe integers cannot enter usize.
    // Once Serde identifies a float or JSON destination, use the original digits.
    fn original_number(self, raw: &str) -> &str {
        if self.plain
            && let Some(digits) = raw.strip_suffix("e0")
            && unsafe_integer(digits)
        {
            return digits;
        }
        raw
    }
}

struct Guard<'a, T>(T, Mode<'a>);

macro_rules! forward {
    ($($method:ident $(($($arg:ident: $ty:ty),*))?),* $(,)?) => {$(
        fn $method<V: Visitor<'de>>(self, $($($arg: $ty,)*)? v: V) -> Result<V::Value, Self::Error> {
            self.0.$method($($($arg,)*)? v)
        }
    )*};
}

macro_rules! checked_float {
    ($method:ident, $ty:ty, $visit:ident) => {
        fn $method<V: Visitor<'de>>(self, v: V) -> Result<V::Value, D::Error> {
            let token = <&RawValue>::deserialize(self.0)?;
            let raw = self.1.original_number(token.get());
            let value = raw.parse::<$ty>().map_err(de::Error::custom)?;
            if !value.is_finite() {
                return Err(de::Error::custom("float outside finite range"));
            }
            // Above the contiguous integer range, compare the actual digits.
            // A cast back to an integer can saturate and hide rounding at MAX.
            if value.abs() >= (1u64 << <$ty>::MANTISSA_DIGITS) as $ty
                && !raw.contains(['.', 'e', 'E'])
                && format!("{value:.0}") != raw
            {
                return Err(de::Error::custom(
                    "integer not exactly representable as a float",
                ));
            }
            v.$visit(value)
        }
    };
}

impl<'de, D: Deserializer<'de>> Deserializer<'de> for Guard<'_, D> {
    type Error = D::Error;
    checked_float!(deserialize_f32, f32, visit_f32);
    checked_float!(deserialize_f64, f64, visit_f64);
    forward! {
        deserialize_bool, deserialize_i8, deserialize_i16, deserialize_i32, deserialize_i64,
        deserialize_i128, deserialize_u8, deserialize_u16, deserialize_u32, deserialize_u64,
        deserialize_u128, deserialize_char, deserialize_str,
        deserialize_string, deserialize_bytes, deserialize_byte_buf, deserialize_unit,
        deserialize_unit_struct(name: &'static str), deserialize_identifier, deserialize_ignored_any,
    }

    fn deserialize_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, D::Error> {
        // A downstream dependency can enable arbitrary_precision independently.
        let id = typeid::of::<V::Value>();
        let precise = Number::from_u128(u128::MAX).is_some();
        let json = id == typeid::of::<Number>() || id == typeid::of::<Value>();
        if precise && json && !self.1.plain && !self.1.private_keys {
            return self.0.deserialize_any(v);
        }
        let raw = <&RawValue>::deserialize(self.0)?.get();
        let raw = if json {
            self.1.original_number(raw)
        } else {
            raw
        };
        match raw.as_bytes()[0] {
            b'{' if self.1.private_keys => return self.1.checked_map(raw, v),
            b'{' | b'[' if self.1.depth >= 127 => {
                return Err(de::Error::custom("recursion limit exceeded"));
            }
            b'{' | b'[' => {
                let mode = Mode {
                    depth: self.1.depth + 1,
                    ..self.1
                };
                return decode_token(raw, |d| d.deserialize_any(Guard(v, mode)))
                    .map_err(de::Error::custom);
            }
            b'-' | b'0'..=b'9' if !(precise && json) => {
                // Typed i128/u128 fields never use deserialize_any. Other wide
                // integers become floats by default or private maps with precision.
                let wide = raw.parse::<u64>().is_err() && raw.parse::<i64>().is_err();
                // A known f64 can receive the parsed float directly, never
                // serde_json's private number map. Keep ambiguous shapes out.
                if precise
                    && (raw == "-0" || wide)
                    && !(raw.contains(['.', 'e', 'E']) && (self.1.allow_decimal)())
                {
                    return Err(de::Error::custom(
                        "ambiguous buffered number; use a concrete numeric field",
                    ));
                }
                if !json {
                    // Serde replays buffered numbers without calling this
                    // deserializer again. Check the narrowest possible float
                    // before losing the original token or the destination.
                    let digits = self.1.original_number(raw);
                    let integer = !digits.contains(['.', 'e', 'E']);
                    let value = if integer {
                        digits.parse::<f64>().map_err(de::Error::custom)?
                    } else {
                        // Keep serde_json's decimal rounding for buffered data.
                        serde_json::from_str::<f64>(raw).map_err(de::Error::custom)?
                    };
                    if self.1.probe == Some(raw.as_ptr()) {
                        return v.visit_f64(value);
                    }
                    let n = value as f32;
                    let rounds = integer
                        && n.abs() >= (1u32 << f32::MANTISSA_DIGITS) as f32
                        && format!("{n:.0}") != digits;
                    if !value.is_finite()
                        || (self.1.probe.is_none()
                            && (!n.is_finite() || rounds)
                            && !(self.1.check)(raw, value))
                    {
                        return Err(de::Error::custom(
                            "lossy buffered number; use a concrete numeric field",
                        ));
                    }
                    if !integer {
                        // Replay the same float we checked, without a second
                        // conversion at the f32 overflow boundary.
                        return v.visit_f64(value);
                    }
                    if wide && self.1.plain {
                        // Keep the marker on the float path so usize still
                        // rejects it, but never replay a rounded integer.
                        if format!("{value:.0}") != digits {
                            return Err(de::Error::custom("lossy buffered integer"));
                        }
                        return v.visit_f64(value);
                    }
                }
                if wide && !raw.contains(['.', 'e', 'E']) {
                    return Err(de::Error::custom(
                        "integer outside i64/u64 range; use a typed 128-bit field or arbitrary_precision",
                    ));
                }
            }
            _ => {}
        }
        decode_token(raw, |d| d.deserialize_any(v)).map_err(de::Error::custom)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        v: V,
    ) -> Result<V::Value, D::Error> {
        if self.1.plain && name == PLAIN {
            return v.visit_borrowed_str(<&RawValue>::deserialize(self.0)?.get());
        }
        self.0.deserialize_newtype_struct(name, Guard(v, self.1))
    }
    fn deserialize_option<V: Visitor<'de>>(self, v: V) -> Result<V::Value, D::Error> {
        self.0.deserialize_option(Guard(v, self.1))
    }
    fn deserialize_seq<V: Visitor<'de>>(self, v: V) -> Result<V::Value, D::Error> {
        self.0.deserialize_seq(Guard(v, self.1))
    }
    fn deserialize_tuple<V: Visitor<'de>>(self, len: usize, v: V) -> Result<V::Value, D::Error> {
        self.0.deserialize_tuple(len, Guard(v, self.1))
    }
    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        len: usize,
        v: V,
    ) -> Result<V::Value, D::Error> {
        self.0.deserialize_tuple_struct(name, len, Guard(v, self.1))
    }
    fn deserialize_map<V: Visitor<'de>>(self, v: V) -> Result<V::Value, D::Error> {
        if self.1.private_keys {
            let raw = <&RawValue>::deserialize(self.0)?;
            return self.1.checked_map(raw.get(), v);
        }
        self.0.deserialize_map(Guard(v, self.1))
    }
    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, D::Error> {
        self.0.deserialize_struct(name, fields, Guard(v, self.1))
    }
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, D::Error> {
        self.0.deserialize_enum(name, variants, Guard(v, self.1))
    }
}

impl<'de, V: Visitor<'de>> Visitor<'de> for Guard<'_, V> {
    type Value = V::Value;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.expecting(f)
    }
    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        self.0.visit_none()
    }
    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        self.0.visit_some(Guard(d, self.1))
    }
    fn visit_newtype_struct<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        self.0.visit_newtype_struct(Guard(d, self.1))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, a: A) -> Result<Self::Value, A::Error> {
        self.0.visit_seq(Guard(a, self.1))
    }
    fn visit_map<A: MapAccess<'de>>(self, a: A) -> Result<Self::Value, A::Error> {
        self.0.visit_map(Guard(a, self.1))
    }
    fn visit_enum<A: EnumAccess<'de>>(self, a: A) -> Result<Self::Value, A::Error> {
        self.0.visit_enum(Guard(a, self.1))
    }
}

impl<'de, S: DeserializeSeed<'de>> DeserializeSeed<'de> for Guard<'_, S> {
    type Value = S::Value;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        self.0.deserialize(Guard(d, self.1))
    }
}
impl<'de, A: SeqAccess<'de>> SeqAccess<'de> for Guard<'_, A> {
    type Error = A::Error;
    fn next_element_seed<S: DeserializeSeed<'de>>(
        &mut self,
        s: S,
    ) -> Result<Option<S::Value>, Self::Error> {
        self.0.next_element_seed(Guard(s, self.1))
    }
}
impl<'de, A: MapAccess<'de>> MapAccess<'de> for Guard<'_, A> {
    type Error = A::Error;
    fn next_key_seed<S: DeserializeSeed<'de>>(
        &mut self,
        s: S,
    ) -> Result<Option<S::Value>, Self::Error> {
        self.0.next_key_seed(s)
    }
    fn next_value_seed<S: DeserializeSeed<'de>>(&mut self, s: S) -> Result<S::Value, Self::Error> {
        self.0.next_value_seed(Guard(s, self.1))
    }
}
impl<'a, 'de, A: EnumAccess<'de>> EnumAccess<'de> for Guard<'a, A> {
    type Error = A::Error;
    type Variant = Guard<'a, A::Variant>;
    fn variant_seed<S: DeserializeSeed<'de>>(
        self,
        s: S,
    ) -> Result<(S::Value, Self::Variant), Self::Error> {
        let (key, value) = self.0.variant_seed(s)?;
        Ok((key, Guard(value, self.1)))
    }
}
impl<'de, A: VariantAccess<'de>> VariantAccess<'de> for Guard<'_, A> {
    type Error = A::Error;
    fn unit_variant(self) -> Result<(), Self::Error> {
        self.0.unit_variant()
    }
    fn newtype_variant_seed<S: DeserializeSeed<'de>>(self, s: S) -> Result<S::Value, Self::Error> {
        self.0.newtype_variant_seed(Guard(s, self.1))
    }
    fn tuple_variant<V: Visitor<'de>>(self, len: usize, v: V) -> Result<V::Value, Self::Error> {
        self.0.tuple_variant(len, Guard(v, self.1))
    }
    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, Self::Error> {
        self.0.struct_variant(fields, Guard(v, self.1))
    }
}
