//! Anything relating to runtime reflection of type information.

use std::fmt::Display;

use ts_rs::{Config, TS};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CodegenType(String);

impl CodegenType {
    pub fn from_type_with_definition<T: TS + 'static + ?Sized>() -> (Self, String, &'static str) {
        // Generate the declaration, which includes `type ... =`, and any generic
        // parameters.
        let declaration = T::decl(&Config::default());

        // Split the declaration into the name and definition.
        let (name, definition) = declaration.split_once("=").expect("valid TS declaration");

        // Process the definition.
        let definition = definition.strip_suffix(';').unwrap().trim().to_string();

        let name = name.strip_prefix("type").unwrap().trim().to_string();

        (Self(name), definition, std::any::type_name::<T>())
    }

    /// Generic parameters are not part of the declared identifier.
    pub(crate) fn identifier(&self) -> &str {
        self.0.split('<').next().unwrap().trim()
    }

    pub(crate) fn parameters(&self) -> impl Iterator<Item = &str> {
        self.0
            .split_once('<')
            .into_iter()
            .flat_map(|(_, params)| params.trim_end_matches('>').split(',').map(str::trim))
    }

    pub fn from_type<T: TS + 'static + ?Sized>() -> Self {
        Self(T::name(&Config::default()))
    }
}

impl Display for CodegenType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
