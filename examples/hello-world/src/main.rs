use qubit::{handler, Router, TypeScript};
use tokio::net::TcpListener;

#[handler(query)]
async fn hello_world() -> String {
    "Hello, world!".to_string()
}

#[tokio::main]
async fn main() {
    // Construct the qubit router
    let router = Router::new().handler(hello_world);

    // Save the type
    router
        .as_codegen()
        .write_type("./bindings.ts", TypeScript::new())
        .unwrap();
    println!("Wrote ./bindings.ts");

    let (qubit_service, qubit_handle) = router.as_rpc(()).into_service();

    // Nest into an Axum router
    let axum_router = axum::Router::<()>::new().nest_service("/rpc", qubit_service);

    let listener = TcpListener::bind("127.0.0.1:9944").await.unwrap();
    println!("Listening at http://127.0.0.1:9944/rpc");
    {
        // Keep the guard in the serving scope, outside Axum's service clones.
        let _shutdown = qubit::ShutdownGuard::new(qubit_handle.clone());
        axum::serve(listener, axum_router)
            .with_graceful_shutdown(async { tokio::signal::ctrl_c().await.unwrap() })
            .await
            .unwrap();
    }
    // Let pending WebSocket replies drain before the Tokio runtime exits.
    qubit_handle.stopped().await;
}
