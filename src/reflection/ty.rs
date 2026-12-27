//! Anything relating to runtime reflection of type information.

use std::fmt::Display;

use ts_rs::{Config, TS};

use crate::codegen::code_chars;

// Ignore delimiters inside nested types, quoted names and field docs.
pub(crate) fn top_level_parts(text: &str, separator: char) -> impl Iterator<Item = &str> {
    let mut depth = 0usize;
    let mut start = 0;
    code_chars(text)
        .chain([(text.len(), separator)])
        .filter_map(move |(i, ch)| {
            match ch {
                '{' | '[' | '(' | '<' => depth += 1,
                '}' | ']' | ')' | '>' => depth = depth.saturating_sub(1),
                _ if ch == separator && depth == 0 => {
                    let part = text[start..i].trim();
                    start = i + 1;
                    return Some(part);
                }
                _ => {}
            }
            None
        })
}

pub(crate) fn parameter_names(list: &str) -> impl Iterator<Item = &str> {
    let inner = list
        .strip_prefix('<')
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or("");
    top_level_parts(inner, ',').filter_map(|param| param.split([' ', '=']).find(|s| !s.is_empty()))
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CodegenType {
    name: String,
    pub(crate) parameters: String,
}

impl CodegenType {
    pub fn from_type_with_definition<T: TS + 'static + ?Sized>() -> (Self, String, &'static str) {
        // Generate the declaration, which includes `type ... =`, and any generic
        // parameters.
        let cfg = Config::default();
        let declaration = T::decl(&cfg);
        // Keep the original name for validation. A rename can itself contain
        // `<` or `=`, neither of which introduces syntax in a wire name.
        let name = T::ident(&cfg);
        let rest = declaration
            .strip_prefix("type ")
            .unwrap()
            .strip_prefix(&name)
            .unwrap();
        // Defaults can contain both `=` and commas before the alias body.
        let parameters = top_level_parts(rest, '=').next().unwrap();
        let definition = rest.trim_start()[parameters.len()..]
            .trim_start()
            .strip_prefix('=')
            .expect("valid TS declaration");

        // Process the definition.
        let definition = definition.strip_suffix(';').unwrap().trim().to_string();

        let parameters = parameters.to_string();
        (
            Self { name, parameters },
            definition,
            std::any::type_name::<T>(),
        )
    }

    /// Generic parameters are not part of the declared identifier.
    pub(crate) fn identifier(&self) -> &str {
        &self.name
    }

    pub(crate) fn parameters(&self) -> impl Iterator<Item = &str> {
        parameter_names(&self.parameters)
    }

    pub fn from_type<T: TS + 'static + ?Sized>() -> Self {
        Self {
            name: T::name(&Config::default()),
            parameters: String::new(),
        }
    }
}

impl Display for CodegenType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{}", self.name, self.parameters)
    }
}
