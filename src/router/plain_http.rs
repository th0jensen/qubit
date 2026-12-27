use std::{collections::HashMap, sync::Arc};

use axum::{
    Json,
    extract::{FromRequest, Query, RawPathParams, Request},
    response::{IntoResponse, Response},
    routing::any,
};
use http::{Method, StatusCode, header::ALLOW};
use jsonrpsee::{MethodCallback, core::server::MethodsError, types::ErrorObjectOwned};
use serde::Deserialize;
use serde_json::value::RawValue;

use super::{HandlerKind, Router};
use crate::ErrorCode;

#[derive(Deserialize)]
struct QueryArgs {
    args: Option<String>,
}

fn error(status: StatusCode, code: ErrorCode) -> Response {
    (status, Json(ErrorObjectOwned::from(code))).into_response()
}

impl<Ctx: 'static + Clone + Send + Sync> Router<Ctx> {
    /// Mount queries (GET `?args=[...]`) and mutations (POST a JSON array) without
    /// a JSON-RPC envelope. Dots within names also accept a slash-separated spelling.
    /// Panics on empty method components or conflicting paths.
    pub fn as_plain_http(&self, ctx: Ctx) -> axum::Router {
        let methods = self.as_rpc(ctx).into_module();
        let mut routes = HashMap::new();
        for (path, handler) in self.handlers.iter() {
            let path: Vec<_> = path.into_iter().map(String::as_str).collect();
            let name = path.join(".");
            // Return types determine whether jsonrpsee actually registered a stream.
            let Some((name, MethodCallback::Sync(_) | MethodCallback::Async(_))) =
                methods.method_with_name(&name)
            else {
                continue;
            };
            let verb = match handler.kind {
                HandlerKind::Query => Method::GET,
                HandlerKind::Mutation => Method::POST,
                HandlerKind::Subscription => continue,
            };
            assert!(
                !name.split('.').any(str::is_empty),
                "empty method component in plain HTTP method `{name}`"
            );
            let literal = path.join("/");
            let alias = literal.contains('.').then(|| literal.replace('.', "/"));
            for route in [Some(literal), alias].into_iter().flatten() {
                assert!(
                    routes.insert(route, (name, verb.clone())).is_none(),
                    "ambiguous plain HTTP path for `{name}`"
                );
            }
        }
        let routes = Arc::new(routes);
        axum::Router::new().route(
            "/{*path}",
            any(move |params: RawPathParams, req: Request| {
                // Parent mounts may have their own capture named `path`.
                let route = params
                    .iter()
                    .last()
                    .and_then(|(_, path)| routes.get(path))
                    .cloned();
                let mut methods = methods.clone();
                async move {
                    let Some((name, verb)) = route else {
                        return error(StatusCode::NOT_FOUND, ErrorCode::MethodNotFound);
                    };
                    if req.method() != verb {
                        return (StatusCode::METHOD_NOT_ALLOWED, [(ALLOW, verb.as_str())])
                            .into_response();
                    }
                    methods.extensions_mut().extend(req.extensions().clone());
                    // Keep each argument's original JSON until the typed handler decodes it.
                    let args: Vec<Box<RawValue>> = if verb == Method::GET {
                        let Some(args) =
                            Query::<QueryArgs>::try_from_uri(req.uri())
                                .ok()
                                .and_then(|q| {
                                    serde_json::from_str(q.args.as_deref().unwrap_or("[]")).ok()
                                })
                        else {
                            return error(StatusCode::BAD_REQUEST, ErrorCode::InvalidParams);
                        };
                        args
                    } else {
                        match Json::from_request(req, &()).await {
                            Ok(Json(args)) => args,
                            Err(e) => {
                                let status = match e.status() {
                                    StatusCode::UNPROCESSABLE_ENTITY => StatusCode::BAD_REQUEST,
                                    status => status,
                                };
                                return error(status, ErrorCode::InvalidParams);
                            }
                        }
                    };
                    match methods.call::<_, Box<RawValue>>(name, args).await {
                        Ok(value) => Json(value).into_response(),
                        Err(MethodsError::JsonRpc(e)) => {
                            let status = if e.code() == ErrorCode::InvalidParams.code() {
                                StatusCode::BAD_REQUEST
                            } else {
                                StatusCode::INTERNAL_SERVER_ERROR
                            };
                            (status, Json(e)).into_response()
                        }
                        Err(_) => {
                            error(StatusCode::INTERNAL_SERVER_ERROR, ErrorCode::InternalError)
                        }
                    }
                }
            }),
        )
    }
}
