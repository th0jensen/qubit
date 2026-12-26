use std::{any::TypeId, collections::HashMap, sync::Arc};

use axum::{
    Json,
    extract::{FromRequest, Path, Query, Request},
    response::{IntoResponse, Response},
    routing::any,
};
use http::{
    Method, StatusCode,
    header::{ACCEPT, ALLOW, CONTENT_TYPE, VARY},
};
use jsonrpsee::{core::server::MethodsError, types::ErrorObjectOwned};
use serde::Deserialize;
use serde_json::value::RawValue;
use ts_rs::{TS, TypeVisitor};

use super::Router;
use crate::handler::{plain_json::WideIntegers, ts::TsTypeTuple};
use crate::{ErrorCode, reflection::handler::HandlerKind};

const MEDIA_TYPE: &str = "application/vnd.qubit.tagged+json";

#[derive(Clone, Default)]
pub(super) struct Arguments(Vec<Argument>);

#[derive(Clone)]
enum Argument {
    PointerInteger,
    Ambiguous,
    Other,
}

impl Arguments {
    pub(super) fn of<P: TsTypeTuple>() -> Self {
        let mut args = Self::default();
        P::visit_tys(&mut args);
        args
    }

    fn accepts(&self, args: &[Box<RawValue>]) -> bool {
        self.0.len() == args.len()
            && self.0.iter().zip(args).all(|(kind, value)| match kind {
                Argument::PointerInteger => value
                    .get()
                    .parse::<i64>()
                    .is_ok_and(|n| n.unsigned_abs() < 1 << 53),
                Argument::Ambiguous => false,
                Argument::Other => true,
            })
    }
}

impl TypeVisitor for Arguments {
    fn visit<T: TS + ?Sized + 'static>(&mut self) {
        let id = TypeId::of::<T>();
        if id == TypeId::of::<usize>() || id == TypeId::of::<isize>() {
            self.0.push(Argument::PointerInteger);
            return;
        }
        // Both 7 and 7n arrive as the same JSON integer. Reject flat numeric
        // unions rather than letting Serde choose the first matching variant.
        if T::output_path().is_none() {
            self.0.push(Argument::Other);
            return;
        }
        let binding = T::inline(&ts_rs::Config::default());
        let mut members = binding.split('|').map(str::trim);
        self.0.push(
            if members.clone().any(|s| s == "number") && members.any(|s| s == "bigint") {
                Argument::Ambiguous
            } else {
                Argument::Other
            },
        );
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QueryArgs {
    args: Option<String>,
}

fn error(status: StatusCode, code: ErrorCode) -> Response {
    (status, Json(ErrorObjectOwned::from(code))).into_response()
}

impl<Ctx: 'static + Clone + Send + Sync> Router<Ctx> {
    /// Build a separately mountable HTTP router for queries (GET) and mutations (POST).
    /// Paths follow the router hierarchy. Send positional arguments as a JSON array in the
    /// `args` query parameter for GET or the JSON body for POST. Success returns the value itself.
    /// Dots within a name also accept the slash-separated spelling used by the client.
    /// Panics if two methods would share a path.
    pub fn as_plain_http(&self, ctx: Ctx) -> axum::Router {
        let methods = self.as_rpc(ctx).into_module();
        let mut routes = HashMap::new();
        for (path, handler) in self.handlers.iter() {
            let verb = match handler.kind {
                HandlerKind::Query => Method::GET,
                HandlerKind::Mutation => Method::POST,
                HandlerKind::Subscription => continue,
            };
            let path: Vec<_> = path.into_iter().map(String::as_str).collect();
            let name = path.join(".");
            let literal = path.join("/");
            let arguments = (handler.plain_args)();
            if literal.contains('.') {
                // Clients receive a flattened RPC name and translate every dot to a slash.
                let alias = literal.replace('.', "/");
                assert!(
                    routes
                        .insert(
                            alias.clone(),
                            (name.clone(), verb.clone(), arguments.clone())
                        )
                        .is_none(),
                    "ambiguous plain HTTP path: {alias}"
                );
            }
            assert!(
                routes
                    .insert(literal.clone(), (name, verb, arguments))
                    .is_none(),
                "ambiguous plain HTTP path: {literal}"
            );
        }
        let routes = Arc::new(routes);
        axum::Router::new().route(
            "/{*path}",
            any(move |Path(path): Path<String>, req: Request| {
                let routes = routes.clone();
                let mut methods = methods.clone();
                async move {
                    let Some((name, verb, arguments)) = routes.get(&path) else {
                        return error(StatusCode::NOT_FOUND, ErrorCode::MethodNotFound);
                    };
                    if req.method() != verb {
                        return (StatusCode::METHOD_NOT_ALLOWED, [(ALLOW, verb.as_str())])
                            .into_response();
                    }
                    methods.extensions_mut().extend(req.extensions().clone());
                    let wide = req.headers().get(ACCEPT).is_some_and(|v| v == MEDIA_TYPE);
                    if wide {
                        methods.extensions_mut().insert(WideIntegers);
                    }
                    let args: Vec<Box<RawValue>> = if verb == Method::GET {
                        match Query::<QueryArgs>::try_from_uri(req.uri())
                            .ok()
                            .and_then(|query| {
                                serde_json::from_str(query.args.as_deref().unwrap_or("[]")).ok()
                            }) {
                            Some(args) => args,
                            None => {
                                return error(StatusCode::BAD_REQUEST, ErrorCode::InvalidParams);
                            }
                        }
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
                    if wide && !arguments.accepts(&args) {
                        return error(StatusCode::BAD_REQUEST, ErrorCode::InvalidParams);
                    }
                    match methods.call::<_, Box<RawValue>>(name, args).await {
                        Ok(value) => {
                            let mime = if wide { MEDIA_TYPE } else { "application/json" };
                            ([(VARY, "Accept"), (CONTENT_TYPE, mime)], Json(value)).into_response()
                        }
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
