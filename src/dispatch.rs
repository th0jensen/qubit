//! Decode at Qubit's wire boundary: serde's `Option` otherwise erases explicit JSON null.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod native;
#[cfg(any(target_arch = "wasm32", all(test, feature = "workers")))]
pub(crate) mod worker;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use tokio::spawn;
#[cfg(target_arch = "wasm32")]
pub(crate) use wasm_bindgen_futures::spawn_local as spawn;

// Only subscription tasks should delay socket teardown, not arbitrary copies of
// request extensions retained by a handler.
#[derive(Clone)]
pub(crate) struct SubscriptionShutdown(pub std::sync::Weak<tokio::sync::watch::Receiver<()>>);

use std::borrow::Cow;

use jsonrpsee::{
    ConnectionId, Extensions, MethodCallback, MethodResponse, MethodSink, Methods,
    core::id_providers::RandomStringIdProvider,
    types::{ErrorCode, Id, Params, TwoPointZero, error::reject_too_big_batch_response},
};
use serde::Deserialize;
use serde_json::value::RawValue;

// jsonrpsee only accepts unsigned numeric IDs. Pass the magnitude to its
// callback and keep the sign local to this request, never in a shared ID map.
struct RequestId<'a> {
    rpc: Id<'a>,
    negative: Option<i64>,
}

impl<'de: 'a, 'a> Deserialize<'de> for RequestId<'a> {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        use serde::de::Error;

        let token = <&RawValue>::deserialize(de)?.get();
        // serde_json normally reads -0 as a float, but arbitrary_precision reads
        // it as an integer. Parse signed tokens before that distinction is lost.
        if token.starts_with('-') {
            let id = token.parse::<i64>().map_err(D::Error::custom)?;
            return Ok(Self {
                rpc: Id::Number(id.unsigned_abs()),
                negative: (id != 0).then_some(id),
            });
        }
        Ok(Self {
            rpc: serde_json::from_str(token).map_err(D::Error::custom)?,
            negative: None,
        })
    }
}

#[derive(Deserialize)]
struct Call<'a> {
    #[serde(rename = "jsonrpc")]
    _version: TwoPointZero,
    #[serde(borrow, default, deserialize_with = "present")]
    id: Option<RequestId<'a>>,
    #[serde(borrow)]
    method: Cow<'a, str>,
    // Only an absent key gets the default. A present null remains the raw text "null".
    #[serde(borrow, default, deserialize_with = "present")]
    params: Option<&'a RawValue>,
    #[serde(borrow, rename = "x-qubit-stream")]
    stream_version: Option<&'a RawValue>,
}

#[derive(Clone)]
pub(crate) struct SeparateItems;

fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    de: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(de).map(Some)
}

struct Reply {
    json: Box<RawValue>,
    code: Option<i32>,
    notify: Option<jsonrpsee::MethodResponseNotifyTx>,
    extensions: Extensions,
    streams: Vec<tokio::sync::mpsc::Receiver<Box<RawValue>>>,
}

impl Reply {
    fn new(response: MethodResponse, negative: Option<i64>) -> Self {
        let code = response.as_error_code();
        let (mut json, notify, extensions) = response.into_parts();
        if let Some(id) = negative {
            // Re-encode only the envelope. Raw payloads preserve null results,
            // wide integers, and any nested fields named `id`.
            let signed = serde_json::value::to_raw_value(&id).unwrap();
            let mut envelope: std::collections::BTreeMap<&str, &RawValue> =
                serde_json::from_str(json.get()).expect("jsonrpsee response");
            envelope.insert("id", &signed);
            json = serde_json::value::to_raw_value(&envelope).expect("valid response payload");
        }
        Self {
            json,
            code,
            notify,
            extensions,
            streams: Vec::new(),
        }
    }

    async fn send(self, sink: &MethodSink) {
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
            spawn(forward);
        }
    }
}

pub(crate) struct Dispatch {
    methods: Methods,
    conn: ConnectionId,
    extensions: Extensions,
    response_limit: usize,
    subscriptions: Option<(MethodSink, jsonrpsee::BoundedSubscriptions)>,
}

impl Dispatch {
    #[cfg(feature = "workers")]
    pub(crate) async fn unary(methods: Methods, input: &str) -> String {
        let dispatch = Self {
            methods,
            conn: ConnectionId(0),
            extensions: Extensions::new(),
            response_limit: jsonrpsee::core::TEN_MB_SIZE_BYTES as usize,
            subscriptions: None,
        };
        let Some(reply) = dispatch.message(input.as_bytes(), false).await else {
            return String::new();
        };
        if let Some(notify) = reply.notify {
            notify.notify(reply.code.is_none());
        }
        String::from(Box::<str>::from(reply.json))
    }

    async fn request(&self, call: Call<'_>, batch: bool, overloaded: bool) -> Option<Reply> {
        let expects_reply = call.id.is_some();
        let RequestId { rpc: id, negative } = call.id.unwrap_or(RequestId {
            rpc: Id::Null,
            negative: None,
        });
        let method = self.methods.method(&call.method);
        // Reserve one byte for the minus sign omitted by jsonrpsee.
        let response_limit = self.response_limit - usize::from(negative.is_some());
        let raw = call.params.map_or("[]", RawValue::get);
        let ext = self.extensions.clone();
        let error = |code: jsonrpsee::types::ErrorObjectOwned| {
            expects_reply.then(|| {
                Reply::new(
                    MethodResponse::error(id.clone(), code).with_extensions(ext.clone()),
                    negative,
                )
            })
        };
        if overloaded && !matches!(method, Some(MethodCallback::Unsubscription(_))) {
            return error(ErrorCode::ServerIsBusy.into());
        }
        if !raw.starts_with(['[', '{']) {
            return error(ErrorCode::InvalidParams.into());
        }
        let params = Params::new(Some(raw));
        let mut stream = None;
        let response = match method {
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
            Some(MethodCallback::Subscription(cb))
                if expects_reply && self.subscriptions.is_some() =>
            {
                let (sink, limit) = self.subscriptions.as_ref()?;
                let Some(permit) = limit.acquire() else {
                    return error(jsonrpsee::types::error::reject_too_many_subscriptions(
                        limit.max(),
                    ));
                };
                // jsonrpsee both sends and returns the handshake. Hold the sent
                // copy until the batch or signed acknowledgement is queued.
                let sink = if batch || negative.is_some() {
                    let (tx, rx) = tokio::sync::mpsc::channel(1);
                    stream = Some(rx);
                    MethodSink::new(tx)
                } else {
                    sink.clone()
                };
                let mut ext = ext;
                if call.stream_version.map(RawValue::get) == Some("2") {
                    ext.insert(SeparateItems);
                }
                cb(
                    id,
                    params,
                    sink,
                    jsonrpsee::SubscriptionState {
                        conn_id: self.conn,
                        id_provider: &RandomStringIdProvider::new(24),
                        subscription_permit: permit,
                    },
                    ext,
                )
                .await
            }
            Some(MethodCallback::Unsubscription(cb)) if self.subscriptions.is_some() => {
                cb(id, params, self.conn, response_limit, ext)
            }
            Some(MethodCallback::Subscription(_) | MethodCallback::Unsubscription(_)) | None => {
                return error(ErrorCode::MethodNotFound.into());
            }
        };
        if !expects_reply || (response.is_subscription() && stream.is_none()) {
            return None;
        }
        let mut reply = Reply::new(response, negative);
        if reply.code.is_none() {
            reply.streams.extend(stream);
        }
        Some(reply)
    }
}

impl Dispatch {
    async fn message(&self, data: &[u8], overloaded: bool) -> Option<Reply> {
        let error = |code| Some(Reply::new(MethodResponse::error(Id::Null, code), None));
        let entry = async |data: &[u8], batch: bool| {
            if batch && !data.starts_with(b"{") {
                error(ErrorCode::InvalidRequest)
            } else if let Ok(call) = serde_json::from_slice::<Call>(data) {
                self.request(call, batch, overloaded).await
            } else if batch || serde_json::from_slice::<&RawValue>(data).is_ok() {
                // Only a valid request envelope establishes a response ID.
                error(ErrorCode::InvalidRequest)
            } else {
                error(ErrorCode::ParseError)
            }
        };
        match data.trim_ascii_start().first() {
            Some(b'[') => {
                let Ok(entries) = serde_json::from_slice::<Vec<&RawValue>>(data) else {
                    return error(ErrorCode::ParseError);
                };
                if entries.is_empty() {
                    return error(ErrorCode::InvalidRequest);
                }
                let mut batch = String::from("[");
                let mut extensions = http::Extensions::new();
                let mut streams = Vec::new();
                let mut entries = entries.into_iter();
                for raw in entries.by_ref() {
                    let Some(reply) = entry(raw.get().as_bytes(), true).await else {
                        continue;
                    };
                    // Account for the comma or closing bracket after the restored ID.
                    if batch.len() + reply.json.get().len() + 1 > self.response_limit {
                        // Overflow limits the reply, not execution. Release buffered
                        // replies and unacknowledged streams before dispatching the rest.
                        drop((batch, extensions, streams, reply));
                        for remaining in entries {
                            drop(entry(remaining.get().as_bytes(), true).await);
                        }
                        let error = reject_too_big_batch_response(self.response_limit);
                        return Some(Reply::new(MethodResponse::error(Id::Null, error), None));
                    }
                    extensions.extend(reply.extensions);
                    streams.extend(reply.streams);
                    batch.push_str(reply.json.get());
                    batch.push(',');
                }
                if batch.len() == 1 {
                    return None;
                }
                batch.pop();
                batch.push(']');
                Some(Reply {
                    json: RawValue::from_string(batch).expect("valid batch"),
                    extensions,
                    streams,
                    code: None,
                    notify: None,
                })
            }
            // Scalars fail Call deserialization, then entry distinguishes valid
            // JSON from malformed input just as it does for invalid objects.
            _ => entry(data, false).await,
        }
    }
}
