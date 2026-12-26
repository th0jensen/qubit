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

    // Create service and handle
    let (qubit_service, qubit_handle) = router.as_rpc(()).into_service();

    // Nest into an Axum router
    let axum_router = axum::Router::<()>::new().nest_service("/rpc", qubit_service);

    let listener = TcpListener::bind("127.0.0.1:9944").await.unwrap();
    println!("Listening at http://127.0.0.1:9944/rpc");
    axum::serve(listener, axum_router).await.unwrap();

    // Shutdown Qubit
    qubit_handle.stop().unwrap();
}
