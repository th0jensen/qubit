use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use futures::{StreamExt, stream::FuturesUnordered};
use jsonrpsee::{BoundedSubscriptions, ConnectionId, Extensions, MethodSink};
use tokio::sync::{mpsc, watch};

#[cfg(target_arch = "wasm32")]
use super::spawn;
use super::{Dispatch, SubscriptionShutdown};
#[cfg(not(target_arch = "wasm32"))]
use tokio::task::spawn_local as spawn;

/// Per-connection limits for [`crate::UnaryRpc::connect_with_limits`].
/// Defaults: 10 MiB per response, 1024 subscriptions and 64 in-flight messages.
#[derive(Clone, Copy, Debug)]
pub struct WorkerSocketLimits {
    /// Maximum bytes for unary results and batch replies, excluding stream notifications.
    pub max_response_bytes: usize,
    /// Maximum simultaneous subscriptions. Zero disables subscriptions.
    pub max_subscriptions: u32,
    /// Concurrent messages. A batch occupies one slot; unsubscribe still runs at capacity.
    pub max_in_flight: usize,
}

impl Default for WorkerSocketLimits {
    fn default() -> Self {
        Self {
            max_response_bytes: jsonrpsee::core::TEN_MB_SIZE_BYTES as usize,
            max_subscriptions: 1024,
            max_in_flight: 64,
        }
    }
}

/// One Worker WebSocket. Drop it on close or error to cancel pending calls and streams.
pub struct WorkerSocket(mpsc::Sender<String>);

impl crate::UnaryRpc {
    /// Reuse the cached POST registry for a new WebSocket. Return false from
    /// `send` if the socket can no longer accept replies.
    pub fn connect(&self, send: impl Fn(&str) -> bool + 'static) -> WorkerSocket {
        self.connect_with_limits(WorkerSocketLimits::default(), send)
    }

    /// Like [`Self::connect`], with limits for this socket only.
    ///
    /// # Panics
    /// Panics for zero response bytes or in-flight slots, or if the subscription
    /// count exceeds [`tokio::sync::Semaphore::MAX_PERMITS`].
    pub fn connect_with_limits(
        &self,
        limits: WorkerSocketLimits,
        send: impl Fn(&str) -> bool + 'static,
    ) -> WorkerSocket {
        assert!(limits.max_response_bytes > 0 && limits.max_in_flight > 0);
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
            response_limit: limits.max_response_bytes,
            subscriptions: Some((
                sink.clone(),
                BoundedSubscriptions::new(limits.max_subscriptions),
            )),
        };
        spawn(async move {
            let mut calls = FuturesUnordered::new();
            loop {
                tokio::select! {
                    // One overflow slot keeps unsubscribe available at capacity.
                    message = messages.recv(), if calls.len() <= limits.max_in_flight => {
                        let Some(text) = message else { break };
                        if messages.is_closed() { break }
                        let overloaded = calls.len() >= limits.max_in_flight;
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

#[cfg(all(test, not(target_arch = "wasm32")))]
#[tokio::test]
async fn socket_limits() {
    use crate::{RegisterableHandler, UnaryRpc};
    use serde_json::{Value, json};
    use tokio::time::{Duration, timeout};

    let defaults = WorkerSocketLimits::default();
    assert_eq!(defaults.max_response_bytes, 10 * 1024 * 1024);
    assert_eq!(defaults.max_subscriptions, 1024);
    assert_eq!(defaults.max_in_flight, 64);

    let mut module = jsonrpsee::RpcModule::new(());
    (|| "x".repeat(256)).register(&mut module, "large".into());
    futures::stream::pending::<u32>.register(&mut module, "idle".into());
    std::future::pending::<u32>.register(&mut module, "wait".into());
    let rpc = UnaryRpc {
        get: Default::default(),
        post: module.into(),
    };
    let limits = WorkerSocketLimits {
        max_response_bytes: 128,
        max_subscriptions: 1,
        max_in_flight: 2,
    };
    let run = async {
        for (config, slots) in [(Some(limits), 2), (None, 64)] {
            let (tx, mut rx) = mpsc::unbounded_channel();
            let send = move |s: &str| tx.send(serde_json::from_str::<Value>(s).unwrap()).is_ok();
            let socket = match config {
                Some(limits) => rpc.connect_with_limits(limits, send),
                None => rpc.connect(send),
            };
            let mut call = async |method: &str, params: Value| {
                let request = json!({"jsonrpc":"2.0", "id":1, "method":method, "params":params});
                assert!(socket.message(request.to_string()));
                rx.recv().await.unwrap()
            };
            let first = call("idle", json!([])).await;
            let id = first["result"].as_str().unwrap();
            let second = call("idle", json!([])).await;
            // Leave one slot for a unary call, then fill it too.
            let wait = r#"{"jsonrpc":"2.0","method":"wait"}"#;
            for _ in 1..slots {
                assert!(socket.message(wait.into()));
            }
            let large = call("large", json!([])).await;
            if config.is_some() {
                assert_eq!(large["error"]["code"], -32008);
                assert_eq!(second["error"]["code"], -32006);
            } else {
                assert_eq!(large["result"], "x".repeat(256));
                assert!(second["result"].is_string());
            }
            assert!(socket.message(wait.into()));
            assert_eq!(call("large", json!([])).await["error"]["code"], -32009);
            assert_eq!(call("idle_unsub", json!([id])).await["result"], true);
        }
    };
    timeout(
        Duration::from_secs(2),
        tokio::task::LocalSet::new().run_until(run),
    )
    .await
    .unwrap();
}
