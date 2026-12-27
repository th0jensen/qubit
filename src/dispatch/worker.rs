use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use futures::{StreamExt, stream::FuturesUnordered};
use jsonrpsee::{BoundedSubscriptions, ConnectionId, Extensions, MethodSink};
use tokio::sync::{mpsc, watch};

use super::{Dispatch, SubscriptionShutdown, spawn};

/// One Worker WebSocket. Drop it on close or error to cancel pending calls and streams.
pub struct WorkerSocket(mpsc::Sender<String>);

impl crate::UnaryRpc {
    /// Reuse the cached POST registry for a new WebSocket. Return false from
    /// `send` if the socket can no longer accept replies.
    pub fn connect(&self, send: impl Fn(&str) -> bool + 'static) -> WorkerSocket {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let (input, mut messages) = mpsc::channel::<String>(64);
        let (output, mut replies) = mpsc::channel(64);
        let sink = MethodSink::new(output);
        let (cancel, receiver) = watch::channel(());
        let receiver = Arc::new(receiver);
        let mut extensions = Extensions::new();
        extensions.insert(SubscriptionShutdown(Arc::downgrade(&receiver)));
        let dispatch = Dispatch {
            methods: self.post.clone(),
            conn: ConnectionId(NEXT.fetch_add(1, Ordering::Relaxed)),
            extensions,
            response_limit: jsonrpsee::core::TEN_MB_SIZE_BYTES as usize,
            subscriptions: Some((sink.clone(), BoundedSubscriptions::new(1024))),
        };
        spawn(async move {
            let mut calls = FuturesUnordered::new();
            loop {
                tokio::select! {
                    // One overflow slot keeps unsubscribe available at capacity.
                    message = messages.recv(), if calls.len() <= 64 => {
                        let Some(text) = message else { break };
                        if messages.is_closed() { break }
                        let overloaded = calls.len() >= 64;
                        let (dispatch, sink) = (&dispatch, &sink);
                        calls.push(async move {
                            if let Some(reply) = dispatch.message(text.as_bytes(), overloaded).await {
                                reply.send(sink).await;
                            }
                        });
                    }
                    _ = calls.next(), if !calls.is_empty() => (),
                    Some(reply) = replies.recv() => if !send(reply.get()) { break },
                }
            }
            drop((cancel, receiver));
        });
        WorkerSocket(input)
    }
}

impl WorkerSocket {
    /// Queue a text frame. Close the socket on failure (closed or full queue).
    pub fn message(&self, text: String) -> bool {
        self.0.try_send(text).is_ok()
    }
}
