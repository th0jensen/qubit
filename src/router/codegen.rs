use std::{
    fs::{File, OpenOptions},
    path::Path,
};

use ts_rs::TypeVisitor;

use crate::{
    FromRequestExtensions, RegisterableHandler,
    codegen::{Backend, Codegen, DependentTypes, HandlerCodegen},
    handler::{marker, response::ResponseValue, ts::TsTypeTuple},
    reflection::handler::HandlerMeta,
    router::{RouterModule, RouterModuleHandler},
};

/// Wrapper around [`Codegen`] for use with a [`Router`].
///
/// [`Router`]: crate::Router
#[derive(Default)]
pub struct CodegenModule(Codegen);

impl CodegenModule {
    /// Create a new instance.
    pub(super) fn new(extra_types: &[fn(&mut DependentTypes)]) -> Self {
        let mut codegen = Codegen::new();
        for visit in extra_types {
            visit(&mut codegen.dependent_types);
        }
        Self(codegen)
    }

    /// Generate a type with the provided backend into a string.
    pub fn generate_type(&self, backend: impl Backend<Vec<u8>>) -> std::io::Result<String> {
        let mut generated_type = Vec::new();
        self.0.generate(&mut generated_type, backend)?;
        Ok(String::from_utf8(generated_type).unwrap())
    }

    /// Generate the TypeScript for this router, and write it to the provided path.
    ///
    /// If a file at the path doesn't exist it will be created. If it does exist, it will be
    /// overwritten. If the directory doesn't exist, an error will be returned.
    pub fn write_type(
        &self,
        output_path: impl AsRef<Path>,
        backend: impl Backend<File>,
    ) -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(output_path)?;
        self.0.generate(&mut file, backend)
    }
}

impl<Ctx> RouterModule<Ctx> for CodegenModule {
    type Handler = HandlerRegister;

    fn visit_handler(&mut self, path: &[&str], handler: &Self::Handler) {
        let reflected = (handler.reflect)(&mut self.0.dependent_types);
        self.0.tree.insert(path, reflected);
    }
}

/// All information required to generate the handler type at runtime.
pub struct HandlerRegister {
    /// Only render types when the caller requests code generation.
    reflect: Box<dyn Fn(&mut DependentTypes) -> HandlerCodegen>,
}

impl<Ctx> RouterModuleHandler<Ctx> for HandlerRegister {
    fn from_handler<F, MSig, MValue: marker::ResponseMarker, MReturn: marker::HandlerReturnMarker>(
        handler: F,
        meta: &'static HandlerMeta,
    ) -> Self
    where
        F: RegisterableHandler<Ctx, MSig, MValue, MReturn>,
        F::Ctx: FromRequestExtensions<Ctx>,
    {
        Self {
            reflect: Box::new(move |dependent_types| {
                // Add all parameter types into the dependent types.
                <F::Params as TsTypeTuple>::visit_tys(dependent_types);
                // Add the return type into the dependent types.
                dependent_types.visit::<<F::Response as ResponseValue<MValue>>::Value>();
                HandlerCodegen::from_handler(meta, &handler)
            }),
        }
    }
}
