use jsonrpsee::RpcModule as JsonRpseeModule;

use crate::{
    FromRequestExtensions, RegisterableHandler,
    handler::marker,
    reflection::handler::HandlerMeta,
    router::{RouterModule, RouterModuleHandler},
};

/// Integration between [`Router`] and [`JsonRpseeModule`].
///
/// [`Router`]: crate::Router
pub struct RpcModule<Ctx>(JsonRpseeModule<Ctx>);

impl<Ctx> RpcModule<Ctx> {
    /// Create a new instance.
    pub(crate) fn new(ctx: Ctx) -> Self {
        Self(JsonRpseeModule::new(ctx))
    }

    /// Consume this module, and expose the underlying [`JsonRpseeModule`].
    pub fn into_module(self) -> JsonRpseeModule<Ctx> {
        self.0
    }
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
impl<Ctx> RpcModule<Ctx> {
    /// Consume this module, and produce a [`tower::Service`].
    pub fn into_service(
        self,
    ) -> (
        impl tower::Service<
            http::Request<axum::body::Body>,
            Error = std::convert::Infallible,
            Future = impl Send,
            Response = impl axum::response::IntoResponse,
        > + Clone,
        jsonrpsee::server::ServerHandle,
    ) {
        use futures::FutureExt;
        use http::{HeaderValue, Method, Request, header};
        use jsonrpsee::server::{Server, stop_channel, ws::is_upgrade_request};
        use std::{collections::HashMap, convert::Infallible};
        use tower::{Service, ServiceBuilder, service_fn};
        let module = self.into_module();
        let (stop_handle, server_handle) = stop_channel();

        let mut tower_service = Server::builder()
            .set_http_middleware(ServiceBuilder::new().map_request(|mut req: Request<_>| {
                // Check if this is a GET request, and if it is convert it to a regular POST.
                if matches!(req.method(), &Method::GET) && !is_upgrade_request(&req) {
                    // Change this request into a regular POST request, and indicate that it should
                    // be a query.
                    *req.method_mut() = Method::POST;

                    // Update the headers.
                    let headers = req.headers_mut();
                    headers.insert(
                        header::CONTENT_TYPE,
                        HeaderValue::from_static("application/json"),
                    );
                    headers.insert(header::ACCEPT, HeaderValue::from_static("application/json"));

                    // Convert the `input` field of the query string into the request body.
                    if let Some(body) = req
                        // Extract the query string.
                        .uri()
                        .query()
                        // Parse the query string.
                        .and_then(|query| serde_qs::from_str::<HashMap<String, String>>(query).ok())
                        // Take out the input.
                        .and_then(|mut query| query.remove("input"))
                        // URL decode the input.
                        .map(|input| urlencoding::decode(&input).unwrap_or_default().to_string())
                    {
                        // TODO: Replace `axum` with something else.
                        *req.body_mut() = axum::body::Body::from(body);
                    }
                };

                req
            }))
            .to_service_builder()
            .build(module, stop_handle);

        let service = service_fn(move |req| {
            let call = tower_service.call(req);

            async move {
                match call.await {
                    Ok(response) => Ok::<_, Infallible>(response),
                    // TODO: This should probably be an internal error
                    Err(_) => unreachable!(),
                }
            }
            .boxed()
        });

        (service, server_handle)
    }
}

#[cfg(feature = "workers")]
impl<Ctx: Send + Sync + 'static> RpcModule<Ctx> {
    /// Keep only actual unary callbacks, including when a stream was annotated as a query.
    /// Build once per isolate, before serving fetch events.
    pub fn into_unary(self) -> crate::UnaryRpc {
        use jsonrpsee::MethodCallback;
        let mut module = self.into_module();
        let streaming: Vec<_> = module
            .method_names()
            .filter(|name| {
                matches!(
                    module.method(name),
                    Some(MethodCallback::Subscription(_) | MethodCallback::Unsubscription(_))
                )
            })
            .collect();
        for name in streaming {
            module.remove_method(name);
        }
        crate::UnaryRpc(module.into())
    }
}

impl<Ctx> RouterModule<Ctx> for RpcModule<Ctx> {
    type Handler = Handler<Ctx>;

    fn visit_handler(&mut self, path: &[&str], handler: &Self::Handler) {
        (handler.0)(&mut self.0, path.join("."));
    }
}

/// Callback function to register a handler against the provided [`JsonRpseeModule`] at the
/// specified path.
///
/// This is a type-erased closure, so it's expected that the closure creator had ownership on the
/// handler implementation, and can move it into the closure.
type HandlerRegistrationFn<Ctx> = Box<dyn Fn(&mut JsonRpseeModule<Ctx>, String)>;

/// Handler representation, which just contains the registration callback.
pub struct Handler<Ctx>(HandlerRegistrationFn<Ctx>);

impl<Ctx> RouterModuleHandler<Ctx> for Handler<Ctx> {
    fn from_handler<F, MSig, MValue: marker::ResponseMarker, MReturn: marker::HandlerReturnMarker>(
        handler: F,
        _meta: &'static HandlerMeta,
    ) -> Self
    where
        F: RegisterableHandler<Ctx, MSig, MValue, MReturn>,
        F::Ctx: FromRequestExtensions<Ctx>,
    {
        Self(Box::new(move |module, path| {
            handler.clone().register(module, path);
        }))
    }
}
