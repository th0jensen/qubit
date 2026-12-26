use qubit::{Router, handler, worker_handler};

#[handler(query, name = "subtract")]
async fn difference(_ctx: (), left: i32, right: i32) -> i32 {
    left - right
}

#[handler(mutation)]
fn greet(_ctx: (), who: String) -> String {
    format!("Hi, {who}!")
}

pub fn router() -> Router<()> {
    Router::new()
        .nest("math", Router::new().handler(worker_handler!(difference)))
        .handler(worker_handler!(greet))
}

#[cfg(target_arch = "wasm32")]
mod worker {
    use wasm_bindgen::prelude::*;

    thread_local! {
        static RPC: qubit::UnaryRpc = super::router().as_rpc(()).into_unary();
    }

    #[wasm_bindgen]
    pub fn bindings() -> String {
        super::router()
            .as_codegen()
            .generate_type(qubit::TypeScript::new())
            .expect("generate Worker bindings")
    }

    #[wasm_bindgen]
    pub async fn rpc(input: String) -> String {
        RPC.with(Clone::clone).call(&input).await
    }
}
