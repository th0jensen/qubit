//! Anything relating to runtime reflection of type information.

use std::fmt::Display;

use ts_rs::{Config, TS};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CodegenType {
    name: String,
    parameters: String,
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
        let (parameters, definition) = rest.split_once('=').expect("valid TS declaration");

        // Process the definition.
        let definition = definition.strip_suffix(';').unwrap().trim().to_string();

        let parameters = parameters.trim().to_string();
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
        self.parameters
            .split_once('<')
            .into_iter()
            .flat_map(|(_, params)| params.trim_end_matches('>').split(',').map(str::trim))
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
