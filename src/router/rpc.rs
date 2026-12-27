use jsonrpsee::RpcModule as JsonRpseeModule;

use crate::{
    FromRequestExtensions, RegisterableHandler,
    handler::marker,
    reflection::handler::{HandlerKind, HandlerMeta},
    router::{RouterModule, RouterModuleHandler},
};

/// Integration between [`Router`] and [`JsonRpseeModule`].
///
/// [`Router`]: crate::Router
pub struct RpcModule<Ctx> {
    module: JsonRpseeModule<Ctx>,
    queries: jsonrpsee::Methods,
    #[cfg(not(target_arch = "wasm32"))]
    max_connections: usize,
    #[cfg(not(target_arch = "wasm32"))]
    max_ws_in_flight: usize,
}

impl<Ctx> RpcModule<Ctx> {
    /// Create a new instance.
    pub(crate) fn new(ctx: Ctx) -> Self {
        Self {
            module: JsonRpseeModule::new(ctx),
            queries: jsonrpsee::Methods::new(),
            #[cfg(not(target_arch = "wasm32"))]
            max_connections: 100,
            #[cfg(not(target_arch = "wasm32"))]
            max_ws_in_flight: 64,
        }
    }

    /// Consume this module, and expose the underlying [`JsonRpseeModule`].
    /// Raw jsonrpsee transports bypass Qubit's decoder: send `params: []` for zero arguments.
    pub fn into_module(self) -> JsonRpseeModule<Ctx> {
        self.module
    }

    /// Cache once per Worker isolate. GET only exposes query callbacks.
    #[cfg(feature = "workers")]
    pub fn into_unary(self) -> crate::UnaryRpc {
        crate::UnaryRpc {
            get: self.queries,
            post: self.module.into(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<Ctx> RpcModule<Ctx> {
    /// Limit concurrent HTTP requests and open WebSockets across all clones of
    /// the service returned by [`Self::into_service`] (default: 100).
    /// Excess requests receive HTTP 429. Zero rejects all requests.
    ///
    /// # Panics
    /// Panics if `max` exceeds [`tokio::sync::Semaphore::MAX_PERMITS`].
    pub fn with_max_connections(mut self, max: usize) -> Self {
        assert!(max <= tokio::sync::Semaphore::MAX_PERMITS);
        self.max_connections = max;
        self
    }

    /// Limit concurrent messages per native WebSocket (default: 64). A batch
    /// runs sequentially in one slot. Open streams don't hold a slot after setup.
    /// At capacity, unsubscribe still runs. Other requests receive `-32009`
    /// and other notifications are dropped without executing.
    ///
    /// # Panics
    /// Panics if `max` is zero or exceeds [`tokio::sync::Semaphore::MAX_PERMITS`].
    pub fn with_max_ws_in_flight(mut self, max: usize) -> Self {
        assert!((1..=tokio::sync::Semaphore::MAX_PERMITS).contains(&max));
        self.max_ws_in_flight = max;
        self
    }

    /// Consume this module, and produce a [`tower::Service`].
    /// Wrap the returned handle in a [`crate::ShutdownGuard`] to request
    /// shutdown automatically when the serving scope ends.
    pub fn into_service(
        self,
    ) -> (
        impl tower::Service<
            http::Request<axum::body::Body>,
            Error = std::convert::Infallible,
            Future = impl Send,
            Response = impl axum::response::IntoResponse,
        > + Clone,
        crate::ServerHandle,
    ) {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let methods = jsonrpsee::Methods::from(self.module);
        let (stop, server_handle) = jsonrpsee::server::stop_channel();
        let connections = jsonrpsee::server::ConnectionGuard::new(self.max_connections);
        let next_id = Arc::new(AtomicUsize::new(0));
        let service = tower::service_fn(move |req| {
            crate::dispatch::native::serve(
                req,
                methods.clone(),
                self.queries.clone(),
                connections.clone(),
                jsonrpsee::ConnectionId(next_id.fetch_add(1, Ordering::Relaxed)),
                stop.clone(),
                self.max_ws_in_flight,
            )
        });
        (service, server_handle)
    }
}

impl<Ctx> RouterModule<Ctx> for RpcModule<Ctx> {
    type Handler = Handler<Ctx>;

    fn visit_handler(&mut self, path: &[&str], handler: &Self::Handler) {
        (handler.0)(self, path.join("."));
    }
}

/// Callback function to register a handler against the provided [`RpcModule`] at the
/// specified path.
///
/// This is a type-erased closure, so it's expected that the closure creator had ownership on the
/// handler implementation, and can move it into the closure.
type HandlerRegistrationFn<Ctx> = Box<dyn Fn(&mut RpcModule<Ctx>, String)>;

/// Handler representation, which just contains the registration callback.
pub struct Handler<Ctx>(HandlerRegistrationFn<Ctx>);

impl<Ctx> RouterModuleHandler<Ctx> for Handler<Ctx> {
    fn from_handler<F, MSig, MValue: marker::ResponseMarker, MReturn: marker::HandlerReturnMarker>(
        handler: F,
        meta: &'static HandlerMeta,
    ) -> Self
    where
        F: RegisterableHandler<Ctx, MSig, MValue, MReturn>,
        F::Ctx: FromRequestExtensions<Ctx>,
    {
        Self(Box::new(move |module, path| {
            handler.clone().register(&mut module.module, path.clone());
            if meta.kind == HandlerKind::Query
                && let Some((
                    name,
                    callback @ (jsonrpsee::MethodCallback::Sync(_)
                    | jsonrpsee::MethodCallback::Async(_)),
                )) = module.module.method_with_name(&path)
            {
                module
                    .queries
                    .verify_and_insert(name, callback.clone())
                    .unwrap();
            }
        }))
    }
}
