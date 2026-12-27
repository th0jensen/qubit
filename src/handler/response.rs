//! Implementation for values that may be returned as a response from
//! [`QubitHandler`](super::QubitHandler). See [`ResponseValue`].

use jsonrpsee::types::ResponsePayload;
use serde::Serialize;
use ts_rs::TS;

use super::marker::*;

/// Unary dispatch and codegen share the same success type. Streams continue
/// to require `ResponseValue` items and cannot opt into this failure path.
pub trait UnaryResponse<M: ResponseMarker, Mode> {
    type Success: ResponseValue<M>;
    fn into_payload(self) -> ResponsePayload<'static, <Self::Success as ResponseValue<M>>::Value>;
}

impl<T: ResponseValue<M>, M: ResponseMarker> UnaryResponse<M, M> for T {
    type Success = T;
    fn into_payload(self) -> ResponsePayload<'static, T::Value> {
        ResponsePayload::success(self.transform())
    }
}

impl<T: ResponseValue<M>, M: ResponseMarker> UnaryResponse<M, MFallible<M>>
    for crate::QubitResult<T>
{
    type Success = T;
    fn into_payload(self) -> ResponsePayload<'static, T::Value> {
        match self {
            Ok(value) => ResponsePayload::success(value.transform()),
            Err(error) => ResponsePayload::error(error),
        }
    }
}

/// Any Rust value that can be returned from a handler. It may require a transform function
/// to turn it into a serialisable value.
pub trait ResponseValue<MValue: ResponseMarker> {
    /// Serialisable value that will be produced.
    type Value: 'static + TS + Clone + Serialize;

    /// Transform into a serialisable value.
    fn transform(self) -> Self::Value;

    fn debug() -> String;
}

/// As a [`ResponseValue`], these values can be directly returned without any
/// transformation.
impl<T> ResponseValue<MTs> for T
where
    T: 'static + TS + Clone + Serialize,
{
    type Value = Self;

    fn transform(self) -> Self::Value {
        self
    }

    fn debug() -> String {
        "TS".to_string()
    }
}

/// As a [`ResponseValue`], the iterator will be collected into a `Vec` before being
/// returned.
///
/// The `MValue` generic is a marker for the value contained within the iterator.
impl<T, MItem> ResponseValue<MIter<MItem>> for T
where
    T: Iterator,
    T::Item: ResponseValue<MItem>,
    MItem: ResponseMarker,
{
    type Value = Vec<<T::Item as ResponseValue<MItem>>::Value>;

    fn transform(self) -> Self::Value {
        self.map(|value| value.transform()).collect()
    }

    fn debug() -> String {
        format!("Iter<{}>", T::Item::debug())
    }
}
