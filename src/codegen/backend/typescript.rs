use std::{
    collections::BTreeMap,
    io::{self, Write},
};

#[cfg(feature = "ts-format")]
use super::ts_format::ConfigurationBuilder;
use crate::{
    Codegen,
    codegen::{Backend, BackendStage, HandlerBackend, HandlerCodegen, QUBIT_HEADER, TypeBackend},
    reflection::{handler::HandlerKind, ty::CodegenType},
    util::Node,
};

fn kind_name(kind: HandlerKind) -> &'static str {
    match kind {
        HandlerKind::Query => "Query",
        HandlerKind::Mutation => "Mutation",
        HandlerKind::Subscription => "Subscription",
    }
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
        fn validate_paths<'a>(
            node: &'a Node<HandlerCodegen>,
            path: &mut Vec<&'a str>,
        ) -> io::Result<()> {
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
            if let Some(previous) = names.insert(name, source) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("conflicting TypeScript name `{name}`: {previous} and {source}"),
                ));
            }
            Ok(())
        };
        register(self.router_name.split('<').next().unwrap().trim(), "router")?;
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
        for (name, _, source) in codegen.dependent_types.definitions.values() {
            register(name.identifier(), *source)?;
        }
        validate_paths(&codegen.tree, &mut Vec::new())
    }

    #[cfg(feature = "ts-format")]
    fn generate(&self, codegen: &Codegen, writer: &mut W) -> std::io::Result<()> {
        use dprint_plugin_typescript::{FormatTextOptions, format_text};

        // ts-rs formats its own exports, but Qubit assembles declarations and the router itself.
        let mut bytes = Vec::new();
        codegen.generate_stages(&mut bytes, self)?;
        let source = String::from_utf8(bytes).map_err(std::io::Error::other)?;
        let formatted = format_text(FormatTextOptions {
            path: "bindings.ts".as_ref(),
            extension: None,
            text: source.clone(),
            config: &self.format_config.build(),
            external_formatter: None,
        })
        .map_err(std::io::Error::other)?;
        writer.write_all(formatted.as_deref().unwrap_or(&source).as_bytes())
    }

    fn begin_with_codegen(&self, writer: &mut W, codegen: &Codegen) -> std::io::Result<()> {
        self.write_preamble(writer, Some(&codegen.tree))
    }

    fn begin(&self, writer: &mut W) -> std::io::Result<()> {
        self.write_preamble(writer, None)
    }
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
            .map(|(name, ty)| format!("{}: {ty}", name.strip_prefix("r#").unwrap_or(name)))
            .collect::<Vec<_>>()
            .join(", ");

        let return_ty = &handler.return_ty;
        let sizes = if handler.has_sizes { ", true" } else { "" };
        write!(writer, "{kind}<[{params}], {return_ty}{sizes}>, ")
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
        writeln!(writer, "export type {name} = {definition};")
    }
}
