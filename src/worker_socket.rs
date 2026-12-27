use std::{
    pin::pin,
    sync::atomic::{AtomicUsize, Ordering},
};

use futures::future::{AbortHandle, abortable, select};
use jsonrpsee::{
    BoundedSubscriptions, ConnectionId, MethodResponse, MethodSink, Methods,
    types::{ErrorCode, Id},
};
use wasm_bindgen_futures::spawn_local;

use crate::dispatch::Dispatch;

/// Worker WebSocket methods shared across connections in one isolate.
pub struct SocketRpc(pub(crate) Methods);

/// One accepted WebSocket. Drop on close or error to cancel outstanding work.
pub struct WorkerSocket {
    dispatch: Dispatch,
    writer: AbortHandle,
}

impl SocketRpc {
    /// Forward each outgoing JSON frame to the socket. Return false on send failure.
    pub fn connect(&self, mut send: impl FnMut(&str) -> bool + 'static) -> WorkerSocket {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let conn = ConnectionId(NEXT.fetch_add(1, Ordering::Relaxed));
        let (tx, mut rx) = tokio::sync::mpsc::channel(64);
        let sink = MethodSink::new(tx);
        let mut methods = self.0.clone();
        let mut extensions = methods.extensions().clone();
        extensions.insert(conn);
        extensions.insert(crate::dispatch::SubscriptionIds::default());
        extensions.insert(sink.clone());
        let (write, writer) = abortable(async move {
            while let Some(frame) = rx.recv().await {
                if !send(frame.get()) {
                    break;
                }
            }
        });
        spawn_local(async move {
            let _ = write.await;
        });
        WorkerSocket {
            dispatch: Dispatch {
                methods,
                conn,
                extensions,
                response_limit: usize::MAX,
                subscriptions: Some((sink, BoundedSubscriptions::new(1024))),
            },
            writer,
        }
    }
}

impl WorkerSocket {
    /// Dispatch one text frame without waiting for other calls on this connection.
    pub fn message(&self, input: String) {
        let dispatch = self.dispatch.clone();
        spawn_local(async move {
            let (sink, _) = dispatch.subscriptions.as_ref().unwrap();
            let handle = async {
                let reply = match serde_json::from_str::<crate::dispatch::Call>(&input) {
                    Ok(call) if input.trim_start().starts_with('{') && call.id.is_some() => {
                        dispatch.call(call).await
                    }
                    Err(e) if !e.is_data() => {
                        MethodResponse::error(Id::Null, ErrorCode::ParseError)
                    }
                    _ => MethodResponse::error(Id::Null, ErrorCode::InvalidRequest),
                };
                // PendingSubscriptionSink sends its own acceptance or rejection.
                if reply.is_method_call() {
                    let success = reply.is_success();
                    let (json, notify, _) = reply.into_parts();
                    if sink.send(json).await.is_ok()
                        && let Some(n) = notify
                    {
                        n.notify(success);
                    }
                }
            };
            select(pin!(sink.closed()), pin!(handle)).await;
        });
    }
}

impl Drop for WorkerSocket {
    fn drop(&mut self) {
        self.writer.abort();
    }
}
