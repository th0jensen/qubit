use std::{
    fs::{self, File},
    path::Path,
};

use ts_rs::{TS, TypeVisitor};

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
pub struct CodegenModule(Codegen);

impl CodegenModule {
    /// Create a new instance.
    pub(crate) fn new() -> Self {
        Self(Codegen::new())
    }

    /// Include `T` and its dependencies even when no handler references them.
    pub fn with_type<T: TS + 'static + ?Sized>(self) -> Self {
        Self(self.0.with_type::<T>())
    }

    /// Generate a type with the provided backend into a string.
    pub fn generate_type(&self, backend: impl Backend<Vec<u8>>) -> std::io::Result<String> {
        let mut generated_type = Vec::new();
        self.0.generate(&mut generated_type, backend)?;
        Ok(String::from_utf8(generated_type).unwrap())
    }

    /// Generate the TypeScript for this router, and write it to the provided path.
    ///
    /// Creates missing parent directories. The TypeScript backend leaves an existing file
    /// untouched when its contents already match the final, optionally formatted output.
    pub fn write_type(
        &self,
        output_path: impl AsRef<Path>,
        backend: impl Backend<File>,
    ) -> std::io::Result<()> {
        let path = output_path.as_ref();
        let bytes = backend.file_bytes(&self.0)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        if let Some(bytes) = bytes {
            match fs::read(path) {
                Ok(existing) if existing == bytes => return Ok(()),
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
                _ => {}
            }
            fs::write(path, bytes)
        } else {
            self.0.generate(&mut File::create(path)?, backend)
        }
    }
}

impl Default for CodegenModule {
    fn default() -> Self {
        Self::new()
    }
}

impl<Ctx> RouterModule<Ctx> for CodegenModule {
    type Handler = HandlerRegister;

    fn visit_handler(&mut self, path: &[&str], handler: &Self::Handler) {
        // Save all dependent types.
        (handler.visit_dependent_types)(&mut self.0.dependent_types);
        // Insert the handler into the graph.
        self.0.tree.insert(path, handler.handler.clone());
    }
}

/// All information required to generate the handler type at runtime.
pub struct HandlerRegister {
    /// Reflected information about the handler.
    pub(super) handler: HandlerCodegen,
    /// Callback to register dependent types for this handler into the provided [`DependentTypes`]
    /// instance.
    visit_dependent_types: Box<dyn Fn(&mut DependentTypes)>,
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
            handler: HandlerCodegen::from_handler(meta, &handler),
            visit_dependent_types: Box::new(move |dependent_types: &mut DependentTypes| {
                // Add all parameter types into the dependent types.
                <F::Params as TsTypeTuple>::visit_tys(dependent_types);
                // Add the return type into the dependent types.
                dependent_types.visit::<<F::Response as ResponseValue<MValue>>::Value>();
            }),
        }
    }
}
