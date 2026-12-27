//! TODO: Explain the utility of markers

use std::marker::PhantomData;

/// Marks how to convert a [`ResponseValue`](super::response::ResponseValue) for serialization.
pub trait ResponseMarker {}

/// Marker for anything that implements [`ts_rs::TS`].
pub struct MTs;
impl ResponseMarker for MTs {}

/// A unary result that can fail at the protocol level.
pub struct MFallible<M: ResponseMarker>(PhantomData<M>);
impl<M: ResponseMarker> ResponseMarker for MFallible<M> {}

/// Marker for anything that implements [`Iterator`]. [`Iterator::Item`] (represented with the
/// `MItem` generic) can be any type that implements [`ResponseMarker`].
pub struct MIter<MItem: ResponseMarker>(PhantomData<MItem>);
impl<MItem> ResponseMarker for MIter<MItem> where MItem: ResponseMarker {}

/// Identifies the return shape of a [`crate::QubitHandler`].
pub trait HandlerReturnMarker {
    const IS_STREAM: bool = false;
}

/// Marker for any [`ResponseMarker`] which is directly returned.
pub struct MResponse<MValue: ResponseMarker>(PhantomData<MValue>);
impl<MValue> HandlerReturnMarker for MResponse<MValue> where MValue: ResponseMarker {}

/// Marks a [`Future`] whose output has the return shape `MReturn`.
pub struct MFuture<MReturn: HandlerReturnMarker>(PhantomData<MReturn>);
impl<MReturn: HandlerReturnMarker> HandlerReturnMarker for MFuture<MReturn> {
    const IS_STREAM: bool = MReturn::IS_STREAM;
}

/// Marker for a [`Stream`](futures::stream::Stream), consisting of [`ResponseMarker`].
pub struct MStream<MValue: ResponseMarker>(PhantomData<MValue>);
impl<MValue: ResponseMarker> HandlerReturnMarker for MStream<MValue> {
    const IS_STREAM: bool = true;
}
