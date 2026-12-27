use std::collections::{BTreeMap, BTreeSet};

use schemars::{JsonSchema, Schema, SchemaGenerator, transform::Transform};
use serde_json::{Value, json};

/// Schemars' standard map schema loses the key type (bool and String even
/// produce identical schemas). Its schema ID retains the key and value IDs,
/// including through type aliases. Only interpret its built-in container IDs;
/// named components are handled on their fields by `rpc_type`.
pub fn map_keys<T: ?Sized + JsonSchema>(schema: &mut Schema) {
    apply(schema, &T::schema_id(), false);
}

// Schemars bypasses field transforms when it merges a flattened schema.
// Supply the constraints before the merge, preserving its special Option handling.
pub struct FlattenedField<T: ?Sized>(std::marker::PhantomData<T>);

impl<T: ?Sized + JsonSchema> JsonSchema for FlattenedField<T> {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        T::schema_name()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let mut schema = T::_schemars_private_non_optional_json_schema(generator);
        apply(&mut schema, &T::schema_id(), true);
        // Schemars extends `properties` destructively. Keep each flattened
        // record separate until the enclosing record has all its direct fields.
        if let Some(fields) = generator
            .transforms_mut()
            .find_map(|t| t.downcast_mut::<WireFields>())
            && let Some(properties) = schema.remove("properties")
        {
            fields.next += 1;
            schema.insert(format!("{FLATTENED}{}", fields.next), properties);
        }
        schema
    }

    fn _schemars_private_is_option() -> bool {
        T::_schemars_private_is_option()
    }
}

const FLATTENED: &str = "x-qubit-flattened-properties-";

#[derive(Clone, Default)]
pub(super) struct WireFields {
    next: usize,
    duplicate: Option<String>,
    result_refs: BTreeMap<String, String>,
}

impl Transform for WireFields {
    fn transform(&mut self, schema: &mut Schema) {
        if let Some(Value::String(id)) = schema.remove(RESULT_ID)
            && let Some(reference) = schema.get("$ref").and_then(Value::as_str)
        {
            self.result_refs.insert(reference.to_owned(), id);
        }
        let Some(obj) = schema.as_object_mut() else {
            return;
        };
        // A manually derived JsonSchema may already have merged its properties.
        if let Some(Value::Array(required)) = obj.get("required") {
            let mut seen = BTreeSet::new();
            if let Some(key) = required
                .iter()
                .filter_map(Value::as_str)
                .find(|key| !seen.insert(*key))
            {
                self.duplicate = Some(key.to_owned());
                return;
            }
        }
        let groups = obj
            .keys()
            .filter(|k| {
                k.strip_prefix(FLATTENED)
                    .and_then(|id| id.parse::<usize>().ok())
                    .is_some_and(|id| (1..=self.next).contains(&id))
            })
            .cloned()
            .collect::<Vec<_>>();
        for group in groups {
            let Some(Value::Object(fields)) = obj.remove(&group) else {
                continue;
            };
            let properties = obj
                .entry("properties")
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .unwrap();
            for (key, value) in fields {
                if properties.insert(key.clone(), value).is_some() {
                    self.duplicate = Some(key);
                    return;
                }
            }
        }
        schemars::transform::transform_subschemas(self, schema);
    }
}

// Separate immediate arguments, not the commas inside a nested map or tuple.
fn arguments(id: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0;
    id.split(move |c| match c {
        '<' | '(' | '[' => {
            depth += 1;
            false
        }
        '>' | ')' | ']' => {
            depth -= 1;
            false
        }
        ',' => depth == 0,
        _ => false,
    })
    .map(str::trim)
}

fn apply(schema: &mut Schema, id: &str, flattened: bool) {
    fn child(value: &mut Value, id: &str) {
        if let Ok(schema) = <&mut Schema>::try_from(value) {
            apply(schema, id, false);
        }
    }
    if !id.contains("Map<") {
        return;
    }
    if let Some(args) = id.strip_prefix("Result<").and_then(|s| s.strip_suffix('>')) {
        if schema.get("$ref").is_some() {
            // Field transforms only see the use site. Carry its type ID to
            // the export pass that owns the referenced definition.
            schema.insert(RESULT_ID.into(), id.into());
        } else if let Some(branches) = schema.get_mut("oneOf").and_then(Value::as_array_mut) {
            for (tag, ty) in ["Ok", "Err"].into_iter().zip(arguments(args)) {
                for branch in &mut *branches {
                    if let Some(payload) = branch.get_mut("properties").and_then(|p| p.get_mut(tag))
                    {
                        child(payload, ty);
                    }
                }
            }
        }
    } else if let Some(args) = id.strip_prefix("Map<").and_then(|s| s.strip_suffix('>')) {
        let mut args = arguments(args);
        let Some(first) = args.next() else { return };
        let value = if let Some(value) = args.next() {
            // A flattened map shares the enclosing object's property names.
            // Its nested maps still own all their keys.
            if !flattened {
                if let Some(names) = property_names(first) {
                    schema.insert("propertyNames".into(), names);
                } else {
                    schema.insert(NEWTYPE_KEY.into(), first.into());
                }
            }
            value
        } else {
            // Map<V> is schemars' ID for a String-keyed map.
            first
        };
        if value.contains("Map<") {
            if let Some(v) = schema.get_mut("additionalProperties") {
                child(v, value);
            }
            for keyword in ["properties", "patternProperties"] {
                if let Some(props) = schema.get_mut(keyword).and_then(Value::as_object_mut) {
                    for v in props.values_mut() {
                        child(v, value);
                    }
                }
            }
        }
    } else if let Some(inner) = id.strip_prefix("Option<").and_then(|s| s.strip_suffix('>')) {
        if let Some(variants) = schema.get_mut("anyOf").and_then(Value::as_array_mut) {
            for v in variants.iter_mut().filter(|v| v["type"] != "null") {
                child(v, inner);
            }
        } else {
            apply(schema, inner, flattened);
        }
    } else if let Some(elements) = id.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        if let Some(items) = schema.get_mut("prefixItems").and_then(Value::as_array_mut) {
            for (v, ty) in items.iter_mut().zip(arguments(elements)) {
                child(v, ty);
            }
        }
    } else if let Some(inner) = id
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .map(|s| {
            s.split_once("; ")
                .filter(|(len, _)| len.parse::<usize>().is_ok())
                .map_or(s, |(_, ty)| ty)
        })
        .or_else(|| id.strip_prefix("Set<").and_then(|s| s.strip_suffix('>')))
        && let Some(item) = schema.get_mut("items")
    {
        child(item, inner);
    }
}

const RESULT_ID: &str = "x-qubit-result-key-schema-id";

const NEWTYPE_KEY: &str = "x-qubit-newtype-key-id";

// A map asks schemars for its key's schema, then discards the integer width.
// Record the field type while the input/output generator still knows both IDs.
pub struct NewtypeField<N: ?Sized, T: ?Sized>(std::marker::PhantomData<(*const N, *const T)>);

impl<N: ?Sized + JsonSchema, T: ?Sized + JsonSchema> JsonSchema for NewtypeField<N, T> {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        format!("QubitNewtypeField<{}>", N::schema_id()).into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let schema = super::wire_schema::<T>(generator);
        if let Some(keys) = generator
            .transforms_mut()
            .find_map(|t| t.downcast_mut::<NewtypeKeys>())
        {
            let id = T::schema_id();
            let leaf = keys
                .0
                .get(id.as_ref())
                .cloned()
                .unwrap_or_else(|| id.into_owned());
            keys.0.insert(N::schema_id().into_owned(), leaf);
        }
        schema
    }
}

#[derive(Clone, Default)]
pub(super) struct NewtypeKeys(BTreeMap<String, String>);

impl Transform for NewtypeKeys {
    fn transform(&mut self, schema: &mut Schema) {
        if let Some(Value::String(key)) = schema.remove(NEWTYPE_KEY)
            && let Some(names) = self.0.get(&key).and_then(|leaf| property_names(leaf))
        {
            schema.insert("propertyNames".into(), names);
        }
        schemars::transform::transform_subschemas(self, schema);
    }
}

impl WireFields {
    pub(super) fn resolve(generator: &mut SchemaGenerator) -> std::io::Result<()> {
        // Keep Schemars' original URI fragments (including escaped names)
        // until all nested Result references have been followed.
        let mut document = schemars::json_schema!({});
        document.insert(
            "definitions".into(),
            Value::Object(generator.take_definitions(false)),
        );
        let fields = generator
            .transforms_mut()
            .find_map(|t| t.downcast_mut::<Self>())
            .expect("OpenRPC wire fields transform");
        fields.transform(&mut document);
        if let Some(key) = fields.duplicate.take() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "duplicate field `{key}` in OpenRPC schema; rename the field or remove #[serde(flatten)]"
                ),
            ));
        }
        let mut resolved = BTreeSet::new();
        while let Some((reference, id)) = fields.result_refs.pop_first() {
            if !resolved.insert(reference.clone()) {
                continue;
            }
            let target = document
                .pointer_mut(&reference)
                .and_then(|v| <&mut Schema>::try_from(v).ok())
                .ok_or_else(|| {
                    std::io::Error::other(format!("missing Result definition: {reference}"))
                })?;
            apply(target, &id, false);
            fields.transform(target);
        }
        if let Some(Value::Object(defs)) = document.remove("definitions") {
            *generator.definitions_mut() = defs;
        }
        Ok(())
    }
}

fn property_names(key: &str) -> Option<Value> {
    if key == bool::schema_id() {
        return Some(json!({"enum":["true", "false"]}));
    }
    if key == char::schema_id() {
        return Some(json!({"minLength":1, "maxLength":1}));
    }
    macro_rules! bounds {
        ($($ty:ty => $nz:ident),*) => { $(if key == <$ty>::schema_id() || key == std::num::$nz::schema_id() {
            ((<$ty>::MIN as i128).unsigned_abs(), <$ty>::MAX as u128, key == <$ty>::schema_id())
        } else)* { return None } };
    }
    let (negative, positive, zero) = bounds!(
        u8 => NonZeroU8, u16 => NonZeroU16, u32 => NonZeroU32, u64 => NonZeroU64,
        u128 => NonZeroU128, usize => NonZeroUsize, i8 => NonZeroI8, i16 => NonZeroI16,
        i32 => NonZeroI32, i64 => NonZeroI64, i128 => NonZeroI128, isize => NonZeroIsize
    );
    let mut choices = vec![positive_decimals(positive)];
    if negative != 0 {
        choices.push(format!("-(?:{})", positive_decimals(negative)));
    }
    if zero {
        // serde_json reads -0 as a float except in its i128 reader.
        choices.push(if key == i128::schema_id() { "-?0" } else { "0" }.into());
    }
    Some(json!({"pattern":format!("^(?:{})$", choices.join("|")),
        // Some Draft 7 validators match `$` before a final newline.
        "not":{"pattern":"[^0-9-]"}}))
}

// Match 1..=max without asking a JSON number validator to round 64/128-bit
// integers. At full width the first differing digit must be below the bound.
fn positive_decimals(max: u128) -> String {
    let max = max.to_string();
    let mut choices = vec![format!("[1-9][0-9]{{0,{}}}", max.len() - 2)];
    for (i, digit) in max.bytes().enumerate() {
        let low = if i == 0 { b'1' } else { b'0' };
        if digit > low {
            choices.push(format!(
                "{}[{}-{}][0-9]{{{}}}",
                &max[..i],
                char::from(low),
                char::from(digit - 1),
                max.len() - i - 1
            ));
        }
    }
    choices.push(max);
    choices.join("|")
}
