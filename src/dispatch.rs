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

// jsonrpsee only accepts unsigned numeric IDs. Pass the magnitude to its
// callback and keep the sign local to this request, never in a shared ID map.
pub(crate) enum RequestId<'a> {
    Standard(Id<'a>),
    Negative(i64),
}

impl<'de: 'a, 'a> Deserialize<'de> for RequestId<'a> {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        use serde::de::Error;

        let token = <&RawValue>::deserialize(de)?.get();
        // serde_json normally reads -0 as a float, but arbitrary_precision reads
        // it as an integer. Parse signed tokens before that distinction is lost.
        if token.starts_with('-') {
            return match token.parse::<i64>().map_err(D::Error::custom)? {
                0 => Ok(Self::Standard(Id::Number(0))),
                id => Ok(Self::Negative(id)),
            };
        }
        serde_json::from_str(token)
            .map(Self::Standard)
            .map_err(D::Error::custom)
    }
}

impl<'a> RequestId<'a> {
    fn into_rpc(self) -> Id<'a> {
        match self {
            Self::Standard(id) => id,
            Self::Negative(id) => Id::Number(id.unsigned_abs()),
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct Call<'a> {
    #[serde(rename = "jsonrpc")]
    _version: TwoPointZero,
    #[serde(borrow, default, deserialize_with = "present")]
    pub id: Option<RequestId<'a>>,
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

pub(crate) struct Reply {
    pub json: Box<RawValue>,
    pub code: Option<i32>,
    pub notify: Option<jsonrpsee::MethodResponseNotifyTx>,
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub extensions: Extensions,
    streams: Vec<tokio::sync::mpsc::Receiver<Box<RawValue>>>,
}

impl Reply {
    pub fn new(response: MethodResponse, negative: Option<i64>) -> Self {
        let code = response.as_error_code();
        let (mut json, notify, _extensions) = response.into_parts();
        if let Some(id) = negative {
            // Re-encode only the envelope. Raw payloads preserve null results,
            // wide integers, and any nested fields named `id`.
            #[derive(Deserialize, serde::Serialize)]
            struct Envelope<'a> {
                jsonrpc: TwoPointZero,
                #[serde(skip_deserializing)]
                id: i64,
                #[serde(
                    borrow,
                    default,
                    deserialize_with = "present",
                    skip_serializing_if = "Option::is_none"
                )]
                result: Option<&'a RawValue>,
                #[serde(
                    borrow,
                    default,
                    deserialize_with = "present",
                    skip_serializing_if = "Option::is_none"
                )]
                error: Option<&'a RawValue>,
            }
            let mut envelope: Envelope =
                serde_json::from_str(json.get()).expect("jsonrpsee response");
            envelope.id = id;
            json = serde_json::value::to_raw_value(&envelope).expect("valid response payload");
        }
        Self {
            json,
            code,
            notify,
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            extensions: _extensions,
            streams: Vec::new(),
        }
    }

    pub async fn send(self, sink: &jsonrpsee::MethodSink) {
        if sink.send(self.json).await.is_err() {
            return;
        }
        if let Some(n) = self.notify {
            n.notify(self.code.is_none());
        }
        for mut stream in self.streams {
            let sink = sink.clone();
            let forward = async move {
                let _handshake = stream.recv().await;
                while let Some(item) = stream.recv().await {
                    if sink.send(item).await.is_err() {
                        break;
                    }
                }
            };
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            tokio::spawn(forward);
            // Worker sockets accept only single calls, and the caller races socket closure.
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            forward.await;
        }
    }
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
    pub async fn request(&self, call: Call<'_>, batch: bool, overloaded: bool) -> Option<Reply> {
        let negative = match &call.id {
            Some(RequestId::Negative(id)) => Some(*id),
            _ => None,
        };
        let method = self.methods.method(&call.method);
        if overloaded && !matches!(method, Some(MethodCallback::Unsubscription(_))) {
            return Some(Reply::new(
                MethodResponse::error(call.id?.into_rpc(), ErrorCode::ServerIsBusy),
                negative,
            ));
        }
        if call.id.is_none() && matches!(method, Some(MethodCallback::Subscription(_))) {
            return None;
        }
        let expects_reply = call.id.is_some();
        // jsonrpsee sends and returns the handshake. Hold its sent copy in the
        // only slot until the batch or signed acknowledgement reaches the wire.
        if (batch || negative.is_some())
            && let Some((_, limit)) = &self.subscriptions
            && matches!(method, Some(MethodCallback::Subscription(_)))
        {
            let (tx, rx) = tokio::sync::mpsc::channel(1);
            let mut dispatch = self.clone();
            dispatch.subscriptions = Some((jsonrpsee::MethodSink::new(tx), limit.clone()));
            let response = dispatch.call(call, method).await;
            let accepted = response.is_subscription() && response.is_success();
            let mut reply = Reply::new(response, negative);
            if accepted {
                reply.streams.push(rx);
            }
            return Some(reply);
        }
        let response = self.call(call, method).await;
        // The sink sent ordinary standalone subscription handshakes directly.
        (expects_reply && !response.is_subscription()).then(|| Reply::new(response, negative))
    }

    async fn call(&self, call: Call<'_>, method: Option<&MethodCallback>) -> MethodResponse {
        // Reserve one byte for the minus sign omitted by jsonrpsee.
        let negative = matches!(call.id, Some(RequestId::Negative(_)));
        let id = call.id.map_or(Id::Null, RequestId::into_rpc);
        let response_limit = self.response_limit - usize::from(negative);
        let raw = call.params.map_or("[]", RawValue::get);
        let mut ext = self.extensions.clone();
        if !raw.starts_with(['[', '{']) {
            return MethodResponse::error(id, ErrorCode::InvalidParams).with_extensions(ext);
        }
        let params = Params::new(Some(raw));
        match method {
            Some(MethodCallback::Sync(cb)) => cb(id, params, response_limit, ext),
            Some(MethodCallback::Async(cb)) => {
                cb(
                    id.into_owned(),
                    params.into_owned(),
                    self.conn,
                    response_limit,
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
                cb(id, params, self.conn, response_limit, ext)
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
