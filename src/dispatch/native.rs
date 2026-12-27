use std::{convert::Infallible, sync::Arc};

use axum::{body::Body, extract::Query};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures::{
    StreamExt,
    io::{BufReader, BufWriter},
};
use http::{Method, Request, StatusCode, header};
use hyper_util::rt::TokioIo;
use jsonrpsee::{
    BatchResponseBuilder, BoundedSubscriptions, ConnectionId, MethodResponse, MethodSink, Methods,
    core::{TEN_MB_SIZE_BYTES as LIMIT, http_helpers::read_header_value},
    server::{
        ConnectionGuard, HttpBody, HttpResponse, StopHandle,
        http::{content_type_is_json, response},
    },
    types::{ErrorCode, Id, error::reject_too_big_request},
};
use serde_json::value::RawValue;
use tokio_util::compat::TokioAsyncReadCompatExt;

use super::Dispatch;

// Only subscription tasks should delay socket teardown, not arbitrary copies of
// request extensions retained by a handler.
#[derive(Clone)]
pub(crate) struct SubscriptionShutdown(pub std::sync::Weak<tokio::sync::watch::Receiver<()>>);

/// Requests WebSocket shutdown when dropped, even if other server handles exist.
/// Keep one guard in the scope that owns the Axum server. Dropping a service
/// clone won't trigger it. Axum still controls when its listener stops accepting
/// connections.
///
/// Dropping the guard doesn't wait for pending replies. To wait for cleanup,
/// keep a handle clone and await [`crate::ServerHandle::stopped`] after the
/// guard and all service clones have been dropped.
#[must_use = "bind the guard to a variable to keep the server running"]
pub struct ShutdownGuard(crate::ServerHandle);

impl ShutdownGuard {
    /// Take ownership of the handle returned by `into_service()`.
    pub fn new(handle: crate::ServerHandle) -> Self {
        Self(handle)
    }
}

impl Drop for ShutdownGuard {
    fn drop(&mut self) {
        // The listener and all WebSockets may already have exited.
        let _ = self.0.stop();
    }
}

impl Dispatch {
    async fn message(
        &self,
        data: &[u8],
        streams: &mut Vec<tokio::sync::mpsc::Receiver<Box<RawValue>>>,
        overloaded: bool,
    ) -> MethodResponse {
        let mut entry = async |data: &[u8], batch: bool| {
            if batch && !data.starts_with(b"{") {
                MethodResponse::error(Id::Null, ErrorCode::InvalidRequest)
            } else if let Ok(call) = serde_json::from_slice::<super::Call>(data) {
                // Only the synchronous unsubscribe callback may run on the reader.
                if overloaded
                    && !matches!(
                        self.methods.method(&call.method),
                        Some(jsonrpsee::MethodCallback::Unsubscription(_))
                    )
                {
                    return match call.id {
                        Some(id) => MethodResponse::error(id, ErrorCode::ServerIsBusy),
                        None => MethodResponse::notification(),
                    };
                }
                // Only an absent id denotes a notification. A present null still needs a reply.
                if call.id.is_some() {
                    if batch
                        && let Some((_, limit)) = &self.subscriptions
                        && matches!(
                            self.methods.method(&call.method),
                            Some(jsonrpsee::MethodCallback::Subscription(_))
                        )
                    {
                        // jsonrpsee both sends and returns the handshake. Keep its sent
                        // copy in the only slot so items wait for the batch response.
                        let (tx, rx) = tokio::sync::mpsc::channel(1);
                        let mut dispatch = self.clone();
                        dispatch.subscriptions = Some((MethodSink::new(tx), limit.clone()));
                        let reply = dispatch.call(call).await;
                        if reply.is_subscription() && reply.is_success() {
                            streams.push(rx);
                        }
                        return reply;
                    }
                    self.call(call).await
                } else {
                    // Subscription callbacks send their own handshake, even without a request id.
                    if matches!(
                        self.methods.method(&call.method),
                        Some(
                            jsonrpsee::MethodCallback::Sync(_)
                                | jsonrpsee::MethodCallback::Async(_)
                                | jsonrpsee::MethodCallback::Unsubscription(_)
                        )
                    ) {
                        self.call(call).await;
                    }
                    MethodResponse::notification().with_extensions(self.extensions.clone())
                }
            } else {
                // prepare_error treats an undecodable id as a syntax error, even in valid JSON.
                let (id, _) = jsonrpsee::prepare_error(data);
                let code = if batch || serde_json::from_slice::<&RawValue>(data).is_ok() {
                    ErrorCode::InvalidRequest
                } else {
                    ErrorCode::ParseError
                };
                MethodResponse::error(id, code)
            }
        };
        match data.trim_ascii_start().first() {
            Some(b'[') => {
                let Ok(entries) = serde_json::from_slice::<Vec<&RawValue>>(data) else {
                    return MethodResponse::error(Id::Null, ErrorCode::ParseError);
                };
                let mut batch = BatchResponseBuilder::new_with_limit(self.response_limit);
                let empty = entries.is_empty();
                for raw in entries {
                    let reply = entry(raw.get().as_bytes(), true).await;
                    if !reply.is_notification()
                        && let Err(error) = batch.append(reply)
                    {
                        return error;
                    }
                }
                if !empty && batch.is_empty() {
                    MethodResponse::notification().with_extensions(self.extensions.clone())
                } else {
                    MethodResponse::from_batch(batch.finish())
                }
            }
            // Scalars fail Call deserialization, then entry distinguishes valid
            // JSON from malformed input just as it does for invalid objects.
            _ => entry(data, false).await,
        }
    }
}

pub(crate) async fn serve(
    mut req: Request<Body>,
    methods: Methods,
    queries: Methods,
    guard: ConnectionGuard,
    conn: ConnectionId,
    stop: StopHandle,
    max_ws_in_flight: usize,
) -> Result<HttpResponse, Infallible> {
    let Some(permit) = guard.try_acquire() else {
        return Ok(response::too_many_requests());
    };
    req.extensions_mut().insert(guard);
    req.extensions_mut().insert(conn);
    let mut dispatch = Dispatch {
        methods,
        conn,
        extensions: req.extensions().clone(),
        response_limit: LIMIT as usize,
        subscriptions: None,
    };
    if soketto::handshake::http::is_upgrade_request(&req) {
        if req.method() != Method::GET {
            return Ok(http::Response::builder()
                .status(StatusCode::METHOD_NOT_ALLOWED)
                .header(header::ALLOW, "GET")
                .body(HttpBody::empty())
                .unwrap());
        }
        // Soketto checks only the encoded length, not the 16-byte nonce.
        let valid_key = read_header_value(req.headers(), header::SEC_WEBSOCKET_KEY)
            .is_some_and(|key| STANDARD.decode_slice(key, &mut [0; 16]) == Ok(16));
        let mut handshake = soketto::handshake::http::Server::new();
        let reply = if valid_key
            && read_header_value(req.headers(), header::SEC_WEBSOCKET_VERSION) == Some("13")
            && let Ok(reply) = handshake.receive_request(&req)
        {
            reply
        } else {
            return Ok(http::Response::builder()
                .status(StatusCode::BAD_REQUEST)
                .header(header::SEC_WEBSOCKET_VERSION, "13")
                .body(HttpBody::empty())
                .unwrap());
        };
        tokio::spawn(async move {
            let _permit = permit;
            let Ok(io) = hyper::upgrade::on(req).await else {
                return;
            };
            let mut builder =
                handshake.into_builder(BufReader::new(BufWriter::new(TokioIo::new(io).compat())));
            builder.set_max_message_size(LIMIT as usize);
            let (mut sender, receiver) = builder.finish();
            let (tx, mut rx) = tokio::sync::mpsc::channel(1024);
            let sink = MethodSink::new(tx);
            dispatch.subscriptions = Some((sink.clone(), BoundedSubscriptions::new(1024)));
            dispatch
                .extensions
                .insert(super::SubscriptionIds::default());
            let (cancel, subscriptions) = tokio::sync::watch::channel(());
            let subscriptions = Arc::new(subscriptions);
            dispatch
                .extensions
                .insert(SubscriptionShutdown(Arc::downgrade(&subscriptions)));
            let dispatch = Arc::new(dispatch);
            // Track accepted calls separately from open subscription sinks. On shutdown
            // they may still have replies to send, even after we stop reading new requests.
            let (pending, mut finished) = tokio::sync::mpsc::channel::<()>(max_ws_in_flight);
            // A disconnect can end the writer before an accepted call finishes.
            // Keep stopped() waiting for each call even after `finished` is dropped.
            let call_stop = stop.clone();
            // Keep an in-progress frame read alive when switching to shutdown mode.
            let messages = futures::stream::unfold(receiver, |mut receiver| async move {
                let mut data = Vec::new();
                let result = receiver.receive_data(&mut data).await.map(|_| data);
                Some((result, receiver))
            });
            tokio::pin!(messages);
            let reader = &mut messages;
            let read = async move {
                while let Some(message) = reader.next().await {
                    let data = match message {
                        Ok(data) => data,
                        Err(soketto::connection::Error::MessageTooLarge { .. }) => {
                            if sink
                                .send_error(Id::Null, reject_too_big_request(LIMIT))
                                .await
                                .is_err()
                            {
                                break;
                            }
                            continue;
                        }
                        _ => break,
                    };
                    // Reserve before spawning. Waiting here would prevent the reader
                    // from seeing unsubscribe and disconnect while all slots are held.
                    let Ok(slot) = pending.clone().try_reserve_owned() else {
                        let reply = dispatch.message(&data, &mut Vec::new(), true).await;
                        if !reply.is_notification() && sink.send(reply.into_json()).await.is_err() {
                            break;
                        }
                        continue;
                    };
                    let dispatch = dispatch.clone();
                    let sink = sink.clone();
                    let pending = (slot, call_stop.clone());
                    tokio::spawn(async move {
                        let _pending = pending;
                        let mut streams = Vec::new();
                        let reply = dispatch.message(&data, &mut streams, false).await;
                        // Standalone subscriptions send their own handshake.
                        let batch = reply.is_batch();
                        if reply.is_method_call() || batch {
                            let success = reply.is_success();
                            let (json, notify, _) = reply.into_parts();
                            if sink.send(json).await.is_err() {
                                return;
                            }
                            if let Some(n) = notify {
                                n.notify(success);
                            }
                            // An oversized batch returns a single error instead. Drop
                            // its receivers so unacknowledged producers are cancelled.
                            if batch {
                                for mut stream in streams {
                                    let sink = sink.clone();
                                    tokio::spawn(async move {
                                        let _handshake = stream.recv().await;
                                        while let Some(item) = stream.recv().await {
                                            if sink.send(item).await.is_err() {
                                                break;
                                            }
                                        }
                                    });
                                }
                            }
                        }
                    });
                }
            };
            {
                let write = async {
                    loop {
                        let msg = tokio::select! {
                            msg = rx.recv() => msg,
                            _ = finished.recv(), if !rx.is_closed() => { rx.close(); continue; }
                        };
                        let Some(msg) = msg else {
                            break;
                        };
                        if sender.send_text(msg.get()).await.is_err()
                            || sender.flush().await.is_err()
                        {
                            break;
                        }
                    }
                };
                tokio::pin!(write);
                // Keep the original receiver through socket close: ServerHandle::stopped()
                // resolves when the last receiver drops, not when shutdown is requested.
                let stopped = tokio::select! { _ = read => false, _ = &mut write => false, _ = stop.clone().shutdown() => true };
                // Cancel even pre-accept context extraction before draining calls:
                // the handshake itself may be keeping `pending` alive.
                drop(subscriptions);
                let _ = cancel.send(());
                if stopped {
                    let disconnected = async { while let Some(Ok(_)) = messages.next().await {} };
                    tokio::select! { _ = disconnected => (), _ = write => () }
                }
            }
            drop(rx);
            // Release producer resources before the connection permit and StopHandle.
            cancel.closed().await;
            let _ = sender.close().await;
        });
        return Ok(reply.map(|()| HttpBody::empty()));
    }
    if req.method() == Method::GET {
        dispatch.methods = queries;
        // Ignore unrelated parameters, but reject duplicate input rather than
        // selecting a request or falling back to the GET body.
        #[derive(serde::Deserialize)]
        struct RpcQuery {
            input: Option<String>,
        }
        let Ok(Query(query)) = Query::<RpcQuery>::try_from_uri(req.uri()) else {
            return Ok(response::malformed());
        };
        if let Some(input) = query.input {
            // The client applies encodeURIComponent before URLSearchParams.
            // Don't decode literal percent escapes inside already decoded JSON.
            let body = if input.trim_start().starts_with('%') {
                let Ok(decoded) = urlencoding::decode(&input) else {
                    return Ok(response::malformed());
                };
                decoded.into_owned()
            } else {
                input
            };
            *req.body_mut() = Body::from(body);
        }
    } else if req.method() != Method::POST {
        return Ok(response::method_not_allowed());
    } else if !content_type_is_json(&req) {
        return Ok(response::unsupported_content_type());
    }
    // jsonrpsee's read_body requires an object or array in the first 128 bytes
    // of the first chunk. Only enforce size here; dispatch needs the full JSON.
    if req
        .headers()
        .get(http::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok()?.parse::<u64>().ok())
        .is_some_and(|size| size > u64::from(LIMIT))
    {
        return Ok(response::too_large(LIMIT));
    }
    let mut body = req.into_body().into_data_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = body.next().await {
        let Ok(chunk) = chunk else {
            return Ok(response::internal_error());
        };
        if chunk.len() > LIMIT as usize - bytes.len() {
            return Ok(response::too_large(LIMIT));
        }
        bytes.extend_from_slice(&chunk);
    }
    let reply = dispatch.message(&bytes, &mut Vec::new(), false).await;
    if reply.is_notification() {
        let mut ack = HttpResponse::new(HttpBody::empty());
        *ack.status_mut() = http::StatusCode::NO_CONTENT;
        *ack.extensions_mut() = reply.into_parts().2;
        Ok(ack)
    } else if reply.as_error_code() == Some(ErrorCode::ParseError.code())
        && !matches!(bytes.trim_ascii_start().first(), Some(b'{' | b'['))
    {
        Ok(response::malformed())
    } else {
        Ok(response::from_method_response(reply))
    }
}
