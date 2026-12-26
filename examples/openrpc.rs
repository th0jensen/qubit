//! `cargo run --example openrpc --features openrpc` prints the OpenRPC document.
use qubit::Router;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Deserialize, Serialize, TS, JsonSchema)]
#[schemars(title = "InventoryBatch")]
struct Batch {
    #[serde(rename = "lineItems")]
    items: Vec<Item>,
}

#[derive(Clone, Deserialize, Serialize, TS, JsonSchema)]
#[schemars(title = "Counter")]
struct Item {
    #[serde(rename(deserialize = "inputCount", serialize = "totalCount"))]
    count: u32,
}

#[qubit::handler(mutation, name = "add")]
async fn increment(_ctx: (), mut batch: Batch, delta: u32) -> qubit::QubitResult<Batch> {
    for item in &mut batch.items {
        item.count += delta;
    }
    Ok(batch)
}

#[qubit::handler(query)]
fn ready() -> bool {
    true
}

fn router() -> Router<()> {
    Router::new()
        .openrpc_handler(ready)
        .nest("inventory", Router::new().openrpc_handler(increment))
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
        let (rpc, _handle) = router().as_rpc(()).into_service();
        let app = axum::Router::new().nest_service("/rpc", rpc);
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let host = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let status = std::process::Command::new(std::env::var_os("INVENTORY_CLIENT").unwrap())
            .arg(format!("http://{host}/rpc"))
            .status()
            .unwrap();
        server.abort();
        assert!(status.success());
    }

    #[test]
    fn refuses_incomplete_or_misleading_documents() {
        // A query annotation does not make a stream's subscription ID a unary result.
        #[qubit::handler(query)]
        fn changes() -> impl futures::Stream<Item = u32> {
            futures::stream::empty()
        }

        let regular = Router::<()>::new().handler(ready);
        assert!(
            regular
                .openrpc("Test", "1")
                .unwrap_err()
                .to_string()
                .contains("ready")
        );
        let stream = Router::<()>::new().openrpc_handler(changes);
        assert!(
            stream
                .openrpc("Test", "1")
                .unwrap_err()
                .to_string()
                .contains("subscription")
        );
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
