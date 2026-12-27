use crate::dispatch::Dispatch;
use jsonrpsee::Methods;

/// Import both the function and its generated metadata module under one name.
#[cfg(target_arch = "wasm32")]
#[macro_export]
macro_rules! worker_handler {
    ($path:path) => {{
        use $path as __qubit_handler;
        (__qubit_handler, &__qubit_handler::META)
    }};
}

/// Use the native registry for the same router on the host.
#[cfg(not(target_arch = "wasm32"))]
#[macro_export]
macro_rules! worker_handler {
    ($path:path) => {
        $path
    };
}

/// Unary JSON-RPC callbacks for a Worker's fetch handler.
#[derive(Clone)]
pub struct UnaryRpc {
    pub(crate) get: Methods,
    pub(crate) post: Methods,
}

impl UnaryRpc {
    /// Execute a POST. An empty string means HTTP 204.
    pub async fn call(&self, input: &str) -> String {
        Dispatch::unary(self.post.clone(), input).await
    }

    /// Execute a query-only GET, including batches and notifications.
    pub async fn call_get(&self, input: &str) -> String {
        Dispatch::unary(self.get.clone(), input).await
    }
}
