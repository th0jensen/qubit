//! `cargo run --example openrpc --features openrpc` prints the OpenRPC document.
use qubit::Router;
use serde::{Deserialize, Serialize};

#[qubit::rpc_type]
#[derive(Clone, Deserialize, Serialize)]
#[schemars(rename = "Batch", title = "InventoryBatch")]
struct Batch<T> {
    #[serde(rename = "lineItems")]
    items: Vec<T>,
}

#[qubit::rpc_type]
#[derive(Clone, Deserialize, Serialize)]
#[schemars(rename = "Item", title = "Counter")]
struct InputItem {
    #[serde(rename = "inputCount")]
    input_count: u32,
}

#[qubit::rpc_type]
#[derive(Clone, Serialize)]
#[schemars(rename = "Item", title = "Counter")]
struct OutputItem {
    #[serde(rename = "totalCount")]
    total_count: u32,
}

#[qubit::handler(mutation, name = "add")]
async fn increment(
    _ctx: (),
    batch: Batch<InputItem>,
    delta: u32,
) -> qubit::QubitResult<Batch<OutputItem>> {
    Ok(Batch {
        items: batch
            .items
            .into_iter()
            .map(|item| OutputItem {
                total_count: item.input_count + delta,
            })
            .collect(),
    })
}

#[qubit::handler(query)]
fn ready() -> bool {
    true
}

fn router() -> Router<()> {
    qubit::handlers!(ready).nest("inventory", qubit::handlers!(increment))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!(
        "{}",
        serde_json::to_string_pretty(&router().openrpc("Inventory", "1.0")?)?
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "requires the generated client built by scripts/check-openrpc-client.sh"]
    async fn generated_client_calls_inventory() {
        call_inventory(std::process::Command::new(
            std::env::var_os("INVENTORY_CLIENT").unwrap(),
        ))
        .await;
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "requires TypeScript and a built workspace client"]
    async fn strict_typescript_calls_inventory() {
        let dir = std::path::Path::new("target/inventory-ts");
        let bindings = router()
            .as_codegen()
            .generate_type(
                qubit::TypeScript::new()
                    .without_ts_nocheck()
                    .with_client_import("../../packages/client/dist/index.js"),
            )
            .unwrap();
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(
            dir.join("consumer.mts"),
            bindings + include_str!("../tests/inventory-consumer.ts.inc"),
        )
        .unwrap();
        assert!(
            std::process::Command::new("node")
                .args([
                    "packages/client/node_modules/typescript/bin/tsc",
                    "--strict",
                    "--module",
                    "esnext",
                    "--moduleResolution",
                    "bundler",
                    "--target",
                    "es2022",
                    "target/inventory-ts/consumer.mts"
                ])
                .status()
                .unwrap()
                .success()
        );
        let mut node = std::process::Command::new("node");
        node.arg(dir.join("consumer.mjs"));
        call_inventory(node).await;
    }

    async fn call_inventory(mut command: std::process::Command) {
        let (rpc, _handle) = router().as_rpc(()).into_service();
        let app = axum::Router::new().nest_service("/rpc", rpc);
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let host = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let status = command.arg(format!("http://{host}/rpc")).status().unwrap();
        server.abort();
        assert!(status.success());
    }

    fn resolve<'a>(doc: &'a Value, schema: &'a Value) -> &'a Value {
        doc.pointer(schema["$ref"].as_str().unwrap().strip_prefix('#').unwrap())
            .unwrap()
    }

    #[tokio::test]
    async fn document_matches_registered_methods_and_wire_values() {
        let router = router();
        let rpc = router.as_rpc(()).into_module();
        let doc = router.openrpc("Inventory", "1.0").unwrap();
        let methods = doc["methods"].as_array().unwrap();
        let mut names: Vec<_> = rpc.method_names().collect();
        names.sort_unstable();
        assert_eq!(
            methods
                .iter()
                .map(|m| m["name"].as_str().unwrap())
                .collect::<Vec<_>>(),
            names
        );
        assert_eq!(names, ["inventory.add", "ready"]);
        assert_eq!(methods[1]["params"], json!([]));
        let method = &methods[0];
        assert_eq!(method["paramStructure"], "by-position");
        assert_eq!(method["params"][0]["name"], "batch");
        assert_eq!(method["params"][1]["name"], "delta");
        let request = json!({"lineItems": [{"inputCount": 3}]});
        let result: Value = rpc.call(names[0], (&request, 4)).await.unwrap();
        assert_eq!(result, json!({"lineItems": [{"totalCount": 7}]}));
        for (schema, value) in [
            (&method["params"][0]["schema"], request),
            (&method["result"]["schema"], result),
        ] {
            let batch = resolve(&doc, schema);
            assert_eq!(batch["required"], json!(["lineItems"]));
            let item = resolve(&doc, &batch["properties"]["lineItems"]["items"]);
            let field = value["lineItems"][0]
                .as_object()
                .unwrap()
                .keys()
                .next()
                .unwrap();
            assert_eq!(item["required"], json!([field]));
            assert_eq!(item["properties"][field]["type"], "integer");
        }
    }
}
