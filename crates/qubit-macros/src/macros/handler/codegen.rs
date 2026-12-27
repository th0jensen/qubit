use proc_macro2::TokenStream;
use quote::quote;

use super::lower::Ir;

pub fn codegen(ir: Ir) -> TokenStream {
    let Ir {
        name,
        kind,
        rpc_name,
        param_names,
        handler,
    } = ir;
    let visibility = &handler.vis;
    let metadata = quote!(::qubit::__private::HandlerMeta {
        kind: #kind,
        name: #rpc_name,
        param_names: &[#(#param_names),*]
    });

    quote! {
        #handler

        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        #visibility mod #name {
            pub static META: ::qubit::__private::HandlerMeta = #metadata;
        }

        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        const _: () = {
            #[::qubit::__private::linkme::distributed_slice(::qubit::__private::HANDLER_DEFINITIONS)]
            #[linkme(crate = ::qubit::__private::linkme)]
            static HANDLER_DEFINITION: fn() -> (::core::any::TypeId, ::qubit::__private::HandlerMeta) = || (
                ::core::any::Any::type_id(&#name),
                #metadata
            );
        };
    }
}
