//! Decode at Qubit's wire boundary: serde's `Option` otherwise erases explicit JSON null.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) mod native;

use std::borrow::Cow;

use jsonrpsee::{
    ConnectionId, Extensions, MethodCallback, MethodResponse, Methods,
    types::{ErrorCode, Id, Params, TwoPointZero},
};
use serde::Deserialize;
use serde_json::value::RawValue;

#[derive(Deserialize)]
pub(crate) struct Call<'a> {
    #[serde(rename = "jsonrpc")]
    _version: TwoPointZero,
    #[serde(borrow, default, deserialize_with = "present")]
    pub id: Option<Id<'a>>,
    #[serde(borrow)]
    method: Cow<'a, str>,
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
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub subscriptions: Option<(jsonrpsee::MethodSink, jsonrpsee::BoundedSubscriptions)>,
}

impl Dispatch {
    pub async fn call(&self, call: Call<'_>) -> MethodResponse {
        let id = call.id.unwrap_or(Id::Null);
        let raw = call.params.map_or("[]", RawValue::get);
        let ext = self.extensions.clone();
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
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Some(MethodCallback::Subscription(cb)) if self.subscriptions.is_some() => {
                let (sink, limit) = self.subscriptions.as_ref().unwrap();
                let Some(permit) = limit.acquire() else {
                    return MethodResponse::error(
                        id,
                        jsonrpsee::types::error::reject_too_many_subscriptions(limit.max()),
                    )
                    .with_extensions(ext);
                };
                cb(
                    id,
                    params,
                    sink.clone(),
                    jsonrpsee::SubscriptionState {
                        conn_id: self.conn,
                        id_provider: &jsonrpsee::server::RandomIntegerIdProvider,
                        subscription_permit: permit,
                    },
                    ext,
                )
                .await
            }
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Some(MethodCallback::Unsubscription(cb)) if self.subscriptions.is_some() => {
                cb(id, params, self.conn, self.response_limit, ext)
            }
            Some(_) => MethodResponse::error(id, ErrorCode::InternalError).with_extensions(ext),
            None => MethodResponse::error(id, ErrorCode::MethodNotFound).with_extensions(ext),
        }
    }
}
