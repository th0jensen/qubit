//! Decode at Qubit's wire boundary: serde's `Option` otherwise erases explicit JSON null.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) mod native;

use std::{
    borrow::Cow,
    sync::{Arc, Mutex},
};

use jsonrpsee::{
    ConnectionId, Extensions, MethodCallback, MethodResponse, Methods,
    types::{ErrorCode, Id, Params, TwoPointZero},
};
use serde::Deserialize;
use serde_json::value::RawValue;

// One counter per socket, shared by every method and concurrent dispatch. A late
// notification from a retired producer must never address a newer subscription.
#[derive(Clone, Default)]
pub(crate) struct SubscriptionIds(Arc<Mutex<u64>>);

#[derive(Debug)]
struct ReservedId(u64);

// Both the subscription ID and the completion count are JavaScript numbers.
pub(crate) fn next_subscription_number(current: u64) -> Option<u64> {
    current.checked_add(1).filter(|&next| next < 1 << 53)
}

impl SubscriptionIds {
    fn reserve(&self) -> Option<ReservedId> {
        let mut last = self.0.lock().unwrap();
        *last = next_subscription_number(*last)?;
        Some(ReservedId(*last))
    }
}

impl jsonrpsee::core::traits::IdProvider for ReservedId {
    fn next_id(&self) -> jsonrpsee::types::SubscriptionId<'static> {
        self.0.into()
    }
}

#[derive(Clone)]
pub(crate) struct SeparateItems;

pub(crate) const ITEM_METHOD: &str = "qubit.item";

#[derive(Deserialize)]
pub(crate) struct Call<'a> {
    #[serde(rename = "jsonrpc")]
    _version: TwoPointZero,
    #[serde(borrow, default, deserialize_with = "present")]
    pub id: Option<Id<'a>>,
    #[serde(borrow)]
    method: Cow<'a, str>,
    #[serde(rename = "x-qubit-stream", default)]
    stream: Option<&'a RawValue>,
    // Only an absent key gets the default. A present null remains the raw text "null".
    #[serde(borrow, default, deserialize_with = "present")]
    params: Option<&'a RawValue>,
}

fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    de: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(de).map(Some)
}

#[derive(Clone)]
pub(crate) struct Dispatch {
    pub methods: Methods,
    pub conn: ConnectionId,
    pub extensions: Extensions,
    pub response_limit: usize,
    pub subscriptions: Option<(jsonrpsee::MethodSink, jsonrpsee::BoundedSubscriptions)>,
}

impl Dispatch {
    pub async fn call(&self, call: Call<'_>) -> MethodResponse {
        let id = call.id.unwrap_or(Id::Null);
        let raw = call.params.map_or("[]", RawValue::get);
        let mut ext = self.extensions.clone();
        if !raw.starts_with(['[', '{']) {
            return MethodResponse::error(id, ErrorCode::InvalidParams).with_extensions(ext);
        }
        let params = Params::new(Some(raw));
        match self.methods.method(&call.method) {
            Some(MethodCallback::Sync(cb)) => cb(id, params, self.response_limit, ext),
            Some(MethodCallback::Async(cb)) => {
                cb(
                    id.into_owned(),
                    params.into_owned(),
                    self.conn,
                    self.response_limit,
                    ext,
                )
                .await
            }
            Some(MethodCallback::Subscription(cb)) if self.subscriptions.is_some() => {
                if call.stream.is_some_and(|version| version.get() == "2") {
                    ext.insert(SeparateItems);
                }
                let (sink, limit) = self.subscriptions.as_ref().unwrap();
                let Some(permit) = limit.acquire() else {
                    return MethodResponse::error(
                        id,
                        jsonrpsee::types::error::reject_too_many_subscriptions(limit.max()),
                    )
                    .with_extensions(ext);
                };
                let Some(reserved) = ext
                    .get::<SubscriptionIds>()
                    .and_then(SubscriptionIds::reserve)
                else {
                    return MethodResponse::error(id, ErrorCode::InternalError)
                        .with_extensions(ext);
                };
                cb(
                    id,
                    params,
                    sink.clone(),
                    jsonrpsee::SubscriptionState {
                        conn_id: self.conn,
                        id_provider: &reserved,
                        subscription_permit: permit,
                    },
                    ext,
                )
                .await
            }
            Some(MethodCallback::Unsubscription(cb)) if self.subscriptions.is_some() => {
                cb(id, params, self.conn, self.response_limit, ext)
            }
            Some(_) => MethodResponse::error(id, ErrorCode::InternalError).with_extensions(ext),
            None => MethodResponse::error(id, ErrorCode::MethodNotFound).with_extensions(ext),
        }
    }
}

#[test]
fn subscription_numbers_cross_i32_but_never_round_or_wrap() {
    assert_eq!(next_subscription_number(2_147_483_647), Some(2_147_483_648));
    assert_eq!(
        next_subscription_number(9_007_199_254_740_990),
        Some(9_007_199_254_740_991)
    );
    assert_eq!(next_subscription_number(9_007_199_254_740_991), None);
    assert_eq!(next_subscription_number(u64::MAX), None);
}

#[test]
fn subscription_ids_stop_at_the_last_safe_integer() {
    let ids = SubscriptionIds::default();
    *ids.0.lock().unwrap() = 9_007_199_254_740_990;
    assert_eq!(ids.clone().reserve().unwrap().0, 9_007_199_254_740_991);
    assert!(ids.reserve().is_none());
    assert!(ids.reserve().is_none());
}
