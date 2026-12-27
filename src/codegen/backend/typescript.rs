use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Write},
};

#[cfg(feature = "ts-format")]
use super::ts_format::ConfigurationBuilder;
use crate::{
    Codegen,
    codegen::{
        Backend, BackendStage, HandlerBackend, HandlerCodegen, MAP_PREFIX, QUBIT_HEADER,
        TypeBackend, code_chars, count_references,
    },
    reflection::{
        handler::HandlerKind,
        ty::{CodegenType, parameter_names, top_level_parts},
    },
    util::Node,
};

fn kind_name(kind: HandlerKind) -> &'static str {
    match kind {
        HandlerKind::Query => "Query",
        HandlerKind::Mutation => "Mutation",
        HandlerKind::Subscription => "Subscription",
    }
}

// An exported alias must work both after `export type` and as a bare type
// reference. Contextual keywords like `type` and `from` remain valid.
fn valid_type_identifier(name: &str) -> bool {
    const RESERVED: &str = "
        break case catch class const continue debugger default delete do else enum export extends
        false finally for function if import in instanceof new null return super switch this throw
        true try typeof var void while with
        implements interface let package private protected public static yield await
        as any bigint boolean infer intrinsic keyof never number object readonly string symbol
        undefined unique unknown";
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| matches!(c, '_' | '$') || unicode_id_start::is_id_start(c))
        && chars.all(|c| {
            matches!(c, '$' | '\u{200c}' | '\u{200d}') || unicode_id_start::is_id_continue(c)
        })
        && !RESERVED.split_ascii_whitespace().any(|word| word == name)
}

/// TypeScript implementation of Qubit type generation.
pub struct TypeScript {
    include_preamble: bool,
    include_ts_nocheck: bool,
    client_import: String,
    #[cfg(feature = "ts-format")]
    format_config: ConfigurationBuilder,
    router_name: String,
}

impl TypeScript {
    /// Create a new TypeScript backend, with `QubitServer` as the router name.
    pub fn new() -> Self {
        Self {
            include_preamble: true,
            include_ts_nocheck: true,
            client_import: "@qubit-rs/client".to_string(),
            #[cfg(feature = "ts-format")]
            format_config: {
                let mut config = ConfigurationBuilder::new();
                config.deno();
                config
            },
            router_name: "QubitServer".to_string(),
        }
    }

    /// Set a custom router name.
    pub fn with_router_name(mut self, router_name: impl ToString) -> Self {
        self.router_name = router_name.to_string();
        self
    }

    /// Omit only `// @ts-nocheck`, keeping the header and client imports.
    pub fn without_ts_nocheck(mut self) -> Self {
        self.include_ts_nocheck = false;
        self
    }

    /// Import handler types from this module instead of `@qubit-rs/client`.
    pub fn with_client_import(mut self, path: impl Into<String>) -> Self {
        self.client_import = path.into();
        self
    }

    /// Customize dprint's Deno preset. Repeated calls build on earlier options.
    #[cfg(feature = "ts-format")]
    pub fn with_format_config(mut self, configure: impl FnOnce(&mut ConfigurationBuilder)) -> Self {
        configure(&mut self.format_config);
        self
    }

    /// Omit all header comments and imports, regardless of other preamble options.
    pub fn without_preamble(mut self) -> Self {
        self.include_preamble = false;
        self
    }
}

impl Default for TypeScript {
    fn default() -> Self {
        Self::new()
    }
}

impl<W: Write> Backend<W> for TypeScript {
    type HandlerBackend = Self;
    type TypeBackend = Self;

    /// Always generate types at the beginning of the file.
    const STAGES: &[BackendStage] = &[BackendStage::Type, BackendStage::Handler];

    fn get_handler_backend(&self) -> &Self::HandlerBackend {
        self
    }

    fn get_type_backend(&self) -> &Self::TypeBackend {
        self
    }

    fn file_bytes(&self, codegen: &Codegen) -> io::Result<Option<Vec<u8>>> {
        let mut bytes = Vec::new();
        self.generate(codegen, &mut bytes)?;
        Ok(Some(bytes))
    }

    fn validate(&self, codegen: &Codegen) -> io::Result<()> {
        if let Some(ty) = &codegen.dependent_types.optional_flatten {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "TypeScript cannot flatten Option fields ({ty}); remove #[serde(flatten)] or use a separate wire type with optional fields"
                ),
            ));
        }
        fn validate_paths<'a>(
            node: &'a Node<HandlerCodegen>,
            path: &mut Vec<&'a str>,
        ) -> io::Result<()> {
            for (name, handler) in &node.items {
                handler.validate_input(name)?;
            }
            for (name, child) in &node.children {
                path.push(name);
                if node.items.contains_key(name) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "TypeScript path `{}` is both a procedure and a namespace; rename the procedure or the namespace",
                            path.join(".")
                        ),
                    ));
                }
                validate_paths(child, path)?;
                path.pop();
            }
            Ok(())
        }

        let mut names = BTreeMap::new();
        let mut register = |name, source| {
            if !valid_type_identifier(name) {
                let hint = if source == "router" {
                    "use with_router_name(\"Api\") or another valid identifier"
                } else {
                    "use #[ts(rename = \"ValidName\")] to change only the TypeScript name"
                };
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "invalid TypeScript declaration identifier `{name}` for {source}; {hint}"
                    ),
                ));
            }
            if let Some(previous) = names.insert(name, source) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("conflicting TypeScript name `{name}`: {previous} and {source}"),
                ));
            }
            Ok(())
        };
        register(self.router_name.as_str(), "router")?;
        for &name in &codegen.dependent_types.builtins {
            register(name, "TypeScript built-in")?;
        }
        let import_source;
        if self.include_preamble {
            import_source = format!("{} import", self.client_import);
            for import in imports(Some(&codegen.tree)) {
                register(import, import_source.as_str())?;
            }
        }
        for (id, (name, body, source)) in &codegen.dependent_types.definitions {
            register(name.identifier(), *source)?;
            validate_record_names(name.identifier(), body)?;
            // Only built-ins can be reached through globalThis. A local alias
            // hidden by a type parameter needs a different parameter name.
            for param in name.parameters() {
                if !valid_type_identifier(param) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "invalid TypeScript parameter `{param}` in `{name}`; rename the Rust type parameter"
                        ),
                    ));
                }
                if codegen
                    .dependent_types
                    .shadowed
                    .get(id)
                    .is_some_and(|s| s == param)
                    || (!codegen.dependent_types.builtins.contains(param)
                        && count_references(body, &format!("{param}<")) > 0)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "TypeScript parameter `{param}` in `{name}` shadows the exported type `{param}`; rename the Rust type parameter"
                        ),
                    ));
                }
            }
            // A bare ts-rs derive can emit `"abc"xyz"` for a Serde rename.
            // Reject it before writing even when the formatter is disabled.
            let mut chars = code_chars(body).peekable();
            while let Some((start, ch)) = chars.next() {
                if ch == '"' {
                    let end = chars.peek().map_or(body.len(), |&(i, _)| i);
                    if !body[start + 1..end].ends_with('"')
                        || chars.peek().is_some_and(|&(_, c)| {
                            c.is_alphanumeric() || matches!(c, '"' | '_' | '$')
                        })
                    {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            format!(
                                "unescaped quote in TypeScript type `{name}`; use #[qubit::ts] or escape the property name with #[ts(rename = ...)]"
                            ),
                        ));
                    }
                }
            }
        }
        validate_paths(&codegen.tree, &mut Vec::new())
    }

    fn generate(&self, codegen: &Codegen, writer: &mut W) -> std::io::Result<()> {
        #[cfg(feature = "ts-format")]
        use dprint_plugin_typescript::{FormatTextOptions, format_text};

        // ts-rs formats its own exports, but Qubit assembles declarations and the router itself.
        let mut bytes = Vec::new();
        codegen.generate_stages(&mut bytes, self)?;
        let source = String::from_utf8(bytes).map_err(std::io::Error::other)?;
        let types = &codegen.dependent_types;
        let source = if source.contains(MAP_PREFIX) {
            let concrete: Vec<_> = types
                .concrete_types
                .iter()
                .map(|resolve| resolve())
                .collect();
            let aliases = types
                .definitions
                .values()
                .filter(|(name, _, _)| !name.to_string().contains('<'))
                .map(|(name, body, _)| (name.identifier(), body.as_str()))
                .chain(
                    concrete
                        .iter()
                        .map(|(name, body)| (name.as_str(), body.as_str())),
                )
                .collect::<BTreeMap<_, _>>();
            for (&name, &body) in &aliases {
                validate_flattened_maps(name, body, &aliases)?;
            }
            for (_, body) in &concrete {
                map_keys(body, &aliases)?;
            }
            map_keys(&source, &aliases)?.unwrap_or(source)
        } else {
            source
        };
        #[cfg(feature = "ts-format")]
        let formatted = format_text(FormatTextOptions {
            path: "bindings.ts".as_ref(),
            extension: None,
            text: source.clone(),
            config: &self.format_config.build(),
            external_formatter: None,
        })
        .map_err(std::io::Error::other)?;
        #[cfg(feature = "ts-format")]
        let source = formatted.unwrap_or(source);
        writer.write_all(source.as_bytes())
    }

    fn begin_with_codegen(&self, writer: &mut W, codegen: &Codegen) -> std::io::Result<()> {
        self.write_preamble(writer, Some(&codegen.tree))
    }

    fn begin(&self, writer: &mut W) -> std::io::Result<()> {
        self.write_preamble(writer, None)
    }
}

fn resolve_alias<'a>(mut ty: &'a str, aliases: &BTreeMap<&str, &'a str>) -> &'a str {
    for _ in 0..aliases.len() {
        let Some(&body) = aliases.get(ty) else { break };
        ty = body;
    }
    ty
}

fn record_ranges(body: &str) -> BTreeMap<usize, usize> {
    let mut stack = Vec::new();
    let mut records = BTreeMap::new();
    for (i, ch) in code_chars(body) {
        match ch {
            '{' => stack.push(i),
            '}' => {
                if let Some(start) = stack.pop() {
                    records.insert(start, i + 1);
                }
            }
            _ => {}
        }
    }
    records
}

fn record_fields(record: &str) -> impl Iterator<Item = (&str, &str)> {
    top_level_parts(&record[1..record.len() - 1], ',').filter_map(|member| {
        let mut parts = top_level_parts(member, ':');
        let field = parts.next()?.trim_end_matches('?');
        let (start, _) = code_chars(field)
            .find(|&(i, ch)| !ch.is_whitespace() && !field[i..].starts_with("/*"))?;
        Some((&field[start..], parts.next()?))
    })
}

fn validate_record_names(name: &str, body: &str) -> io::Result<()> {
    // ts-rs merges flattened records into a single object literal. An intervening
    // map leaves an intersection instead; both sides still share the same keys.
    let mut records = record_ranges(body);
    while let Some((start, end)) = records.pop_first() {
        let mut names = BTreeSet::new();
        let mut record = &body[start..end];
        let mut cursor = end;
        loop {
            if !record.starts_with(MAP_PREFIX) {
                for (field, _) in record_fields(record) {
                    let field = field
                        .strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .unwrap_or(field);
                    if !names.insert(field) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            format!(
                                "duplicate field `{field}` in `{name}`; rename the field or remove #[serde(flatten)]"
                            ),
                        ));
                    }
                }
            }
            let Some((next, last)) = next_record(body, cursor, &records) else {
                break;
            };
            records.remove(&next);
            record = &body[next..last];
            cursor = last;
        }
    }
    Ok(())
}

fn next_record(
    body: &str,
    cursor: usize,
    records: &BTreeMap<usize, usize>,
) -> Option<(usize, usize)> {
    let rest = body[cursor..]
        .strip_prefix(')')
        .unwrap_or(&body[cursor..])
        .strip_prefix(" & ")?;
    let next = body.len() - rest.strip_prefix('(').unwrap_or(rest).len();
    Some((next, *records.get(&next)?))
}

// TypeScript applies every index signature covering a key, regardless of
// which flattened map supplied it on the wire.
fn validate_flattened_maps(
    name: &str,
    body: &str,
    aliases: &BTreeMap<&str, &str>,
) -> io::Result<()> {
    if !body.contains(MAP_PREFIX) || !body.contains(" & ") {
        return Ok(());
    }
    let records = record_ranges(body);
    let index = |start: usize, end: usize| {
        let inner = body[start..end]
            .strip_prefix(MAP_PREFIX)?
            .strip_suffix(" }")?;
        let (end, _) = code_chars(inner).find(|&(_, ch)| ch == ']')?;
        let (key, tail) = (&inner[..end], &inner[end + 1..]);
        let value = tail.trim_start_matches('?').strip_prefix(": ")?;
        Some((resolve_alias(key, aliases), resolve_alias(value, aliases)))
    };
    // After JSON encoding, integer keys share a domain and unit enum
    // variants can also spell a boolean or integer key.
    let covers = |domain: &str, key: &str| match domain {
        "string" => true,
        "number" | "bigint" => {
            // A `${bigint}` index includes signed integer literals, but not
            // arbitrary strings that parse as integers (e.g. "01" or "+7").
            let literal = key.trim_matches('"');
            let digits = literal.strip_prefix('-').unwrap_or(literal);
            let radix = match digits.as_bytes() {
                [b'0', b'x' | b'X', ..] => 16,
                [b'0', b'o' | b'O', ..] => 8,
                [b'0', b'b' | b'B', ..] => 2,
                _ => 10,
            };
            matches!(key, "number" | "bigint")
                || if radix == 10 {
                    !digits.is_empty()
                        && (digits == "0" || !digits.starts_with('0'))
                        && digits.bytes().all(|b| b.is_ascii_digit())
                } else {
                    digits.len() > 2 && digits[2..].chars().all(|c| c.is_digit(radix))
                }
                || (domain == "number"
                    && literal
                        .parse::<f64>()
                        .is_ok_and(|n| n.to_string() == literal))
        }
        "boolean" => matches!(key, "boolean" | "\"true\"" | "\"false\""),
        _ => domain == key,
    };
    for (&start, &end) in &records {
        let left = index(start, end);
        let mut cursor = end;
        while let Some((next, last)) = next_record(body, cursor, &records) {
            cursor = last;
            let (record, domain, value) = match (left, index(next, last)) {
                (Some((a, first)), Some((b, second))) => {
                    if first != second
                        && top_level_parts(a, '|')
                            .any(|x| top_level_parts(b, '|').any(|y| covers(x, y) || covers(y, x)))
                    {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            format!(
                                "cannot represent `{name}` in TypeScript: overlapping flattened maps require both `{first}` and `{second}` for the same key; remove #[serde(flatten)] and nest the maps"
                            ),
                        ));
                    }
                    continue;
                }
                (Some((domain, value)), None) => (&body[next..last], domain, value),
                (None, Some((domain, value))) => (&body[start..end], domain, value),
                _ => continue,
            };

            for (field, ty) in record_fields(record) {
                // Compare a JSON key literal, not a TS identifier or an optional marker.
                let quoted;
                let key = if field.starts_with('"') {
                    field
                } else {
                    quoted = format!("\"{field}\"");
                    &quoted
                };
                if !top_level_parts(domain, '|').any(|part| covers(part, key)) {
                    continue;
                }
                let resolved = resolve_alias(ty, aliases);
                if matches!(value, "unknown" | "any")
                    || value == ty
                    || value == resolved
                    || top_level_parts(value, '|').any(|part| part == resolved)
                {
                    continue;
                }
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "cannot represent `{name}` in TypeScript: field `{field}` has type `{ty}`, but the flattened `{domain}` map requires `{value}` for this key; remove #[serde(flatten)] and nest the map"
                    ),
                ));
            }
        }
    }
    Ok(())
}

// ts-rs renders maps as mapped types. JSON object keys are strings, even when
// their Rust type is a wide integer. Leave values and standalone aliases alone.
fn map_keys(source: &str, aliases: &BTreeMap<&str, &str>) -> io::Result<Option<String>> {
    // A mapped variable scopes both the key constraint and the value. Choose
    // a fresh name only when `key` already occurs outside ts-rs's binders.
    let mut binding = String::from("key");
    while source.split(MAP_PREFIX).any(|part| {
        part.split(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '$'))
            .any(|word| word == binding)
    }) {
        binding.push('_');
    }
    let mut output = String::new();
    let mut copied = 0;
    let mut parameters = "";
    for (i, ch) in code_chars(source) {
        // Each emitted declaration starts a fresh scope, including the router.
        if ch == 'e'
            && let Some(header) = source[i..].strip_prefix("export type ")
        {
            let name = top_level_parts(header, '=').next().unwrap();
            parameters = name.find('<').map_or("", |start| &name[start..]);
        }
        if ch != '{' || !source[i..].starts_with(MAP_PREFIX) {
            continue;
        }
        let start = i + MAP_PREFIX.len();
        let Some((len, _)) = code_chars(&source[start..]).find(|&(_, c)| c == ']') else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unterminated TypeScript map key",
            ));
        };
        let end = start + len;
        let key = &source[start..end];
        // Explicit TypeScript overrides can supply their own mapped types.
        if key.starts_with("keyof ") || key.contains(" as ") {
            continue;
        }
        if binding != "key" {
            output.push_str(&source[copied..i]);
            output.push_str(&format!("{{ [{binding} in "));
            copied = start;
        }
        let mut ty = key;
        // Only the original reference is local. An alias body resolves globally.
        if !parameter_names(parameters)
            .any(|param| key.split(['<', '>', ',', ' ']).any(|part| part == param))
        {
            ty = resolve_alias(key, aliases);
        }
        match ty {
            "string" => continue,
            // ts-rs spells usize, isize and narrower integers alike. Preserve
            // numeric lookups and allow exact keys beyond MAX_SAFE_INTEGER.
            "number" => {
                output.push_str(&source[copied..end]);
                output.push_str(" | `${bigint}`");
            }
            "bigint" | "boolean" => {
                output.push_str(&source[copied..start]);
                output.push_str(&format!("`${{{key}}}`"));
            }
            _ if code_chars(ty).any(|(_, c)| matches!(c, '{' | '['))
                || ty.starts_with("Array<")
                || count_references(ty, "null") != 0 =>
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("unsupported TypeScript map key `{key}`; use a string or integer key"),
                ));
            }
            // Unit enum keys already form a valid union of string literals.
            _ if code_chars(ty).all(|(_, c)| matches!(c, '"' | '\'' | '`' | ' ' | '|')) => {
                output.push_str(&source[copied..end]);
            }
            _ => {
                // A generic key's concrete type is known only at the use site.
                output.push_str(&source[copied..end]);
                output.push_str(&format!(
                    " as {binding} extends bigint | boolean ? `${{{binding}}}` : number extends {binding} ? number | `${{bigint}}` : {binding} & (string | number)"
                ));
            }
        }
        copied = end;
        // A map need not contain every possible key. ts-rs already marks
        // direct enums optional, but not aliases, booleans or generic keys.
        if !matches!(ty, "number" | "bigint") && source[end..].starts_with("]:") {
            output.push_str("]?");
            copied += 1;
        }
    }
    if copied == 0 {
        return Ok(None);
    }
    output.push_str(&source[copied..]);
    Ok(Some(output))
}

fn imports(tree: Option<&Node<HandlerCodegen>>) -> impl Iterator<Item = &'static str> {
    fn uses(node: &Node<HandlerCodegen>, kind: HandlerKind) -> bool {
        node.items.values().any(|handler| handler.kind == kind)
            || node.children.values().any(|child| uses(child, kind))
    }

    [
        HandlerKind::Query,
        HandlerKind::Mutation,
        HandlerKind::Subscription,
    ]
    .into_iter()
    .filter(move |&kind| tree.is_none_or(|node| uses(node, kind)))
    .map(kind_name)
}

impl TypeScript {
    fn write_preamble(
        &self,
        writer: &mut impl Write,
        tree: Option<&Node<HandlerCodegen>>,
    ) -> std::io::Result<()> {
        if self.include_preamble {
            writeln!(writer, "/* eslint-disable */")?;
            if self.include_ts_nocheck {
                writeln!(writer, "// @ts-nocheck")?;
            }

            writeln!(writer, "/*")?;
            writeln!(writer, "{QUBIT_HEADER}")?;
            writeln!(writer, "*/")?;

            let imports = imports(tree).collect::<Vec<_>>().join(", ");
            if !imports.is_empty() {
                write!(writer, "import type {{ {imports} }} from ")?;
                serde_json::to_writer(&mut *writer, &self.client_import)?;
                writeln!(writer, ";")?;
            }
        }

        Ok(())
    }
}

impl<W: Write> HandlerBackend<W> for TypeScript {
    fn begin(&self, writer: &mut W) -> std::io::Result<()> {
        write!(writer, "export type {} = ", self.router_name)
    }

    fn end(&self, writer: &mut W) -> std::io::Result<()> {
        writeln!(writer, ";")
    }

    fn write_key(&self, key: &str, writer: &mut W) -> std::io::Result<()> {
        if !key.is_empty()
            && key.bytes().enumerate().all(|(i, b)| {
                b.is_ascii_alphabetic()
                    || matches!(b, b'_' | b'$')
                    || (i != 0 && b.is_ascii_digit())
            })
        {
            write!(writer, "{key}: ")
        } else {
            serde_json::to_writer(&mut *writer, key)?;
            write!(writer, ": ")
        }
    }

    fn write_handler(&self, handler: &HandlerCodegen, writer: &mut W) -> std::io::Result<()> {
        let kind = kind_name(handler.kind);

        let params = handler
            .params
            .iter()
            .map(|(name, ty, _)| format!("{}: {ty}", name.strip_prefix("r#").unwrap_or(name)))
            .collect::<Vec<_>>()
            .join(", ");

        let return_ty = &handler.return_ty;
        write!(writer, "{kind}<[{params}], {return_ty}")?;
        let mut indices = handler
            .params
            .iter()
            .enumerate()
            .filter_map(|(i, (_, _, sizes))| sizes.then_some(i));
        if let Some(first) = indices.next() {
            write!(writer, ", {}, {first}", handler.has_sizes)?;
            for index in indices {
                write!(writer, " | {index}")?;
            }
        } else if handler.has_sizes {
            write!(writer, ", true")?;
        }
        write!(writer, ">, ")
    }

    fn begin_nested(&self, _root: bool, writer: &mut W) -> std::io::Result<()> {
        write!(writer, "{{ ")
    }

    fn end_nested(&self, root: bool, writer: &mut W) -> std::io::Result<()> {
        write!(writer, "}}")?;

        if !root {
            write!(writer, ", ")?;
        }

        Ok(())
    }
}

impl<W: Write> TypeBackend<W> for TypeScript {
    fn write_type(
        &self,
        name: &CodegenType,
        definition: &str,
        writer: &mut W,
    ) -> std::io::Result<()> {
        write!(writer, "export type {}", name.identifier())?;
        // A helper can be shadowed in a default as well as in the body.
        for (definition, suffix) in [(name.parameters.as_str(), " = "), (definition, ";\n")] {
            let mut copied = 0;
            let mut previous = None;
            for (i, ch) in code_chars(definition) {
                if ch.is_whitespace() || definition[i..].starts_with("/*") {
                    continue;
                }
                // ts-rs treats the empty string as a valid unquoted identifier.
                if matches!(previous, Some('{' | ','))
                    && (ch == ':' || definition[i..].starts_with("?:"))
                {
                    write!(writer, "{}\"\"", &definition[copied..i])?;
                    copied = i;
                }
                // A bare `Array` can be the user's parameter. Only an applied
                // `Array<T>` in that same declaration refers to the global helper.
                if ch == '<' {
                    let helper = definition[..i]
                        .rsplit(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '$' | '.'))
                        .next()
                        .unwrap();
                    if matches!(helper, "Array" | "Record")
                        && name.parameters().any(|p| p == helper)
                    {
                        let start = i - helper.len();
                        write!(writer, "{}globalThis.", &definition[copied..start])?;
                        copied = start;
                    }
                }
                previous = Some(ch);
            }
            write!(writer, "{}{suffix}", &definition[copied..])?;
        }
        Ok(())
    }
}
