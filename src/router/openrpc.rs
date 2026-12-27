use std::{collections::BTreeMap, io};

use schemars::{JsonSchema, Schema, SchemaGenerator, generate::SchemaSettings};
use serde_json::{Value, json};

use super::*;
use crate::handler::response::ResponseValue;

mod map_keys;
pub use map_keys::{FlattenedField, NewtypeField, map_keys};
use map_keys::{NewtypeKeys, ResultRefs};
use schemars::transform::Transform;

fn wire_schema<T: ?Sized + JsonSchema>(generator: &mut SchemaGenerator) -> Schema {
    let mut schema = generator.subschema_for::<T>();
    map_keys::<T>(&mut schema);
    schema
}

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
                params: wire_schema::<F::Params>,
                result: wire_schema::<<F::Response as ResponseValue<MValue>>::Value>,
            });
        })
    }

    /// Generate a complete OpenRPC 1.3.2 document, or list the missing methods.
    pub fn openrpc(&self, title: &str, version: &str) -> io::Result<Value> {
        let doc = self.openrpc_partial(title, version)?;
        if let Some(missing) = doc.get("x-qubit-missing-methods") {
            return Err(io::Error::other(format!(
                "missing OpenRPC schemas for {missing}; register with handlers! or openrpc_handler"
            )));
        }
        Ok(doc)
    }

    /// Export documented handlers and list every omitted RPC method in
    /// `x-qubit-missing-methods`. Duplicate method names are still an error.
    pub fn openrpc_partial(&self, title: &str, version: &str) -> io::Result<Value> {
        enum Call {
            Unary,
            Subscribe,
            Unsubscribe,
        }
        let mut entries = BTreeMap::new();
        for (path, handler) in self.handlers.iter() {
            if path.iter().any(|part| part.is_empty()) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "empty RPC method name",
                ));
            }
            let name = path
                .into_iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(".");
            let method = handler.openrpc.as_ref();
            let mut insert = |name: String, call| {
                if entries.contains_key(&name) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("duplicate RPC method `{name}`"),
                    ));
                }
                entries.insert(name, (call, method));
                Ok(())
            };
            if handler.subscription {
                insert(format!("{name}_unsub"), Call::Unsubscribe)?;
                insert(name, Call::Subscribe)?;
            } else {
                insert(name, Call::Unary)?;
            }
        }

        // Serde can give the same Rust type different input and output shapes.
        // Keep two namespaces, with references rooted at the OpenRPC document.
        let settings = SchemaSettings::draft07()
            .with_transform(NewtypeKeys::default())
            .with_transform(schemars::transform::RecursiveTransform(integer_bounds));
        let mut input = settings
            .clone()
            .with_transform(ComponentRefs("Input"))
            .into_generator();
        let mut output = settings
            .for_serialize()
            .with_transform(ComponentRefs("Output"))
            .into_generator();
        let mut methods = Vec::new();
        let mut missing = Vec::new();
        let mut input_refs = ResultRefs::default();
        let mut output_refs = ResultRefs::default();
        let id = json!({"type":"string"});
        for (name, (call, method)) in entries {
            let Some(method) = method else {
                missing.push(name);
                continue;
            };
            if matches!(call, Call::Unsubscribe) {
                methods.push(json!({"name":name,"paramStructure":"by-position",
                    "params":[{"name":"subscription","required":true,"schema":id}],
                    "result":{"name":"removed","schema":{"type":"boolean"}},"x-qubit-transport":"websocket"}));
                continue;
            }
            let tuple = schema(&mut input, method.params, &mut input_refs);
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
            let result = schema(&mut output, method.result, &mut output_refs);
            let mut entry = json!({
                "name": name, "paramStructure": "by-position", "params": params,
                "result": {"name": "result", "schema": result}
            });
            if matches!(call, Call::Subscribe) {
                entry["result"] = json!({"name":"subscription", "schema":id});
                entry["x-qubit-transport"] = json!("websocket");
                let params = |value: Value| {
                    json!({
                        "type":"object", "required":["subscription","result"],
                        "properties":{"subscription":id,"result":value}
                    })
                };
                let close = json!({
                    "type":"object", "required":["close_stream","count"],
                    "properties":{
                        "close_stream":id,"count":{"type":"integer","minimum":0}
                    }
                });
                entry["x-qubit-subscription"] = json!({
                    "unsubscribe":format!("{name}_unsub"),
                    "notification":format!("{name}_notif"),
                    "paramsSchema":params(json!({"anyOf":[result, close]})),
                    "framing":{
                        "requestFields":{"x-qubit-stream":2},
                        "item":{"notification":"qubit.item","paramsSchema":params(result)},
                        "close":{"notification":format!("{name}_notif"),"paramsSchema":params(close)}
                    }
                });
            }
            methods.push(entry);
        }
        let mut schemas = BTreeMap::new();
        for (prefix, mut generator, refs) in [
            ("Input", input, input_refs),
            ("Output", output, output_refs),
        ] {
            refs.resolve(&mut generator)?;
            for (name, mut schema) in generator.take_definitions(true) {
                let name = format!("{prefix}{name}");
                // A shared custom title would collapse distinct input/output models on dereference.
                if let Some(obj) = schema.as_object_mut() {
                    obj.insert("title".into(), json!(name));
                }
                schemas.insert(name, schema);
            }
        }
        let mut doc = json!({
            "openrpc": "1.3.2", "info": {"title": title, "version": version}, "methods": methods,
            "components": {"schemas": schemas}
        });
        if !missing.is_empty() {
            doc["x-qubit-missing-methods"] = json!(missing);
        }
        Ok(doc)
    }
}

// Draft 7 treats Schemars' integer formats as annotations. Add numeric
// assertions only when serde_json can carry the endpoint without rounding.
fn integer_bounds(schema: &mut Schema) {
    let Some(ty) = schema.get("type") else { return };
    if ty != "integer"
        && !ty.as_array().is_some_and(|types| {
            types.iter().any(|t| t == "integer") && !types.iter().any(|t| t == "number")
        })
    {
        return;
    }
    macro_rules! range {
        ($ty:ty) => {
            (<$ty>::MIN as i128, <$ty>::MAX as u128)
        };
    }
    let (min, max) = match schema.get("format").and_then(Value::as_str) {
        Some("int8") => range!(i8),
        Some("uint8") => range!(u8),
        Some("int16") => range!(i16),
        Some("uint16") => range!(u16),
        Some("int32") => range!(i32),
        Some("uint32") => range!(u32),
        Some("int64") => range!(i64),
        Some("uint64") => range!(u64),
        Some("int128") => range!(i128),
        Some("uint128") => range!(u128),
        Some("int") => range!(isize),
        Some("uint") => range!(usize),
        _ => return,
    };
    for (keyword, bound) in [
        ("minimum", serde_json::Number::from_i128(min)),
        ("maximum", serde_json::Number::from_u128(max)),
    ] {
        let Some(bound) = bound.map(Value::Number) else {
            continue;
        };
        match schema.get(keyword) {
            None => {
                schema.insert(keyword.into(), bound);
            }
            Some(existing) if existing != &bound => {
                // Intersect with custom bounds without comparing through f64.
                if let Some(all) = schema
                    .ensure_object()
                    .entry("allOf")
                    .or_insert_with(|| json!([]))
                    .as_array_mut()
                {
                    all.push(json!({(keyword):bound}));
                }
            }
            _ => {}
        }
    }
}

#[derive(Clone)]
struct ComponentRefs(&'static str);

impl schemars::transform::Transform for ComponentRefs {
    fn transform(&mut self, schema: &mut Schema) {
        // A Serde struct tag is emitted on serialization only. Unlike enum
        // tags it is just an unknown field to the deserializer.
        if let Some(Value::Object(tags)) = schema.remove("x-qubit-output-tag")
            && self.0 == "Output"
        {
            for (key, value) in tags {
                schema
                    .ensure_object()
                    .entry("properties")
                    .or_insert_with(|| json!({}))[&key] = json!({"type":"string","const":value});
                if let Some(required) = schema
                    .ensure_object()
                    .entry("required")
                    .or_insert_with(|| json!([]))
                    .as_array_mut()
                {
                    required.push(json!(key));
                }
            }
        }
        if let Some(Value::String(reference)) =
            schema.as_object_mut().and_then(|obj| obj.get_mut("$ref"))
            && let Some(name) = reference.strip_prefix("#/definitions/")
        {
            *reference = format!("#/components/schemas/{}{name}", self.0);
        }
        schemars::transform::transform_subschemas(self, schema);
    }
}

fn schema(
    generator: &mut SchemaGenerator,
    make: fn(&mut SchemaGenerator) -> Schema,
    refs: &mut ResultRefs,
) -> Value {
    let mut schema = make(generator);
    refs.transform(&mut schema);
    for transform in generator.transforms_mut() {
        transform.transform(&mut schema);
    }
    schema.to_value()
}
