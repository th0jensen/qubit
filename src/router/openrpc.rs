use std::{collections::BTreeMap, io};

use schemars::{JsonSchema, Schema, SchemaGenerator, generate::SchemaSettings};
use serde_json::{Value, json};

use super::*;
use crate::{handler::response::ResponseValue, reflection::handler::HandlerKind};

pub(super) struct Method {
    meta: &'static HandlerMeta,
    params: fn(&mut SchemaGenerator) -> Schema,
    result: fn(&mut SchemaGenerator) -> Schema,
}

impl<Ctx: 'static + Clone + Send + Sync> Router<Ctx> {
    /// Register an RPC handler and retain schema generation for its wire types.
    /// Contexts do not need to implement `JsonSchema`.
    pub fn openrpc_handler<F, MSig, MValue, MReturn>(self, handler: HandlerInput<F>) -> Self
    where
        F: RegisterableHandler<Ctx, MSig, MValue, MReturn>,
        F::Ctx: FromRequestExtensions<Ctx>,
        MValue: marker::ResponseMarker,
        MReturn: marker::HandlerReturnMarker,
        F::Params: JsonSchema,
        <F::Response as ResponseValue<MValue>>::Value: JsonSchema,
    {
        self.register(handler, |entry, meta| {
            entry.openrpc = Some(Method {
                meta,
                params: SchemaGenerator::subschema_for::<F::Params>,
                result: SchemaGenerator::subschema_for::<
                    <F::Response as ResponseValue<MValue>>::Value,
                >,
            });
        })
    }

    /// Generate an OpenRPC 1.3.2 document. Fails if any method lacks a schema
    /// or is a subscription: a stream item is not a subscribe call's result.
    pub fn openrpc(&self, title: &str, version: &str) -> io::Result<Value> {
        let mut entries = BTreeMap::new();
        for (path, handler) in self.handlers.iter() {
            let name = path
                .into_iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(".");
            let method = handler.openrpc.as_ref().ok_or_else(|| {
                io::Error::other(format!(
                    "{name}: register with openrpc_handler to export its schema"
                ))
            })?;
            if method.meta.kind == HandlerKind::Subscription {
                return Err(io::Error::other(format!(
                    "{name}: OpenRPC subscription export is unsupported"
                )));
            }
            if entries.insert(name.clone(), method).is_some() {
                return Err(io::Error::other(format!("duplicate method: {name}")));
            }
        }

        // Serde can give the same Rust type different input and output shapes.
        // Keep two namespaces, with references rooted at the OpenRPC document.
        let mut settings = SchemaSettings::draft07();
        settings.definitions_path = "/components/schemas/Input/definitions".into();
        let mut input = settings.clone().into_generator();
        settings.definitions_path = "/components/schemas/Output/definitions".into();
        let mut output = settings.for_serialize().into_generator();
        let mut methods = Vec::new();
        for (name, method) in entries {
            let tuple = schema(&mut input, method.params);
            let items = tuple
                .get("items")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default();
            if items.len() != method.meta.param_names.len() {
                return Err(io::Error::other(format!(
                    "{name}: positional schema does not match parameter names"
                )));
            }
            let params: Vec<_> = method
                .meta
                .param_names
                .iter()
                .zip(items)
                .map(|(name, schema)| json!({"name": name, "required": true, "schema": schema}))
                .collect();
            methods.push(json!({
                "name": name, "paramStructure": "by-position", "params": params,
                "result": {"name": "result", "schema": schema(&mut output, method.result)}
            }));
        }
        Ok(json!({
            "openrpc": "1.3.2", "info": {"title": title, "version": version}, "methods": methods,
            "components": {"schemas": {
                "Input": {"definitions": input.take_definitions(true)},
                "Output": {"definitions": output.take_definitions(true)}
            }}
        }))
    }
}

fn schema(generator: &mut SchemaGenerator, make: fn(&mut SchemaGenerator) -> Schema) -> Value {
    let mut schema = make(generator);
    for transform in generator.transforms_mut() {
        transform.transform(&mut schema);
    }
    schema.to_value()
}
