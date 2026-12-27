use inventory_client::{InputBatch, InputItem, Inventory, OutputBatch};
use jsonrpc_client_core::Transport;
use jsonrpc_client_http::{HttpHandle, HttpTransport};
use serde_json::{json, Value};
use std::time::Duration;

// jsonrpc-client-core stringifies Rust identifiers. Restore only the wire name
// from the inventory document, leaving argument and result handling to the client.
struct InventoryTransport {
    http: HttpHandle,
    document: Value,
}

impl Transport for InventoryTransport {
    type Future = <HttpHandle as Transport>::Future;
    type Error = <HttpHandle as Transport>::Error;

    fn get_next_id(&mut self) -> u64 {
        self.http.get_next_id()
    }

    fn send(&self, data: Vec<u8>) -> Self::Future {
        let mut request: Value = serde_json::from_slice(&data).unwrap();
        let generated = request["method"].as_str().unwrap();
        let wire_name = self.document["methods"]
            .as_array()
            .unwrap()
            .iter()
            .map(|method| method["name"].as_str().unwrap())
            .find(|name| name.replace('.', "").eq_ignore_ascii_case(generated))
            .expect("unknown inventory method");
        request["method"] = wire_name.into();
        self.http.send(serde_json::to_vec(&request).unwrap())
    }
}

fn main() {
    let transport = HttpTransport::new()
        .timeout(Duration::from_secs(10))
        .standalone()
        .unwrap();
    let mut client = Inventory::new(InventoryTransport {
        http: transport.handle(&std::env::args().nth(1).unwrap()).unwrap(),
        document: serde_json::from_str(include_str!("../inventory.json")).unwrap(),
    });
    assert!(client.Ready().call().unwrap());
    let batch = InputBatch {
        line_items: vec![InputItem { input_count: 3 }, InputItem { input_count: 11 }],
    };
    let result: OutputBatch = client.InventoryAdd(batch, 4).call().unwrap();
    assert_eq!(result.line_items[0].total_count, 7);
    assert_eq!(result.line_items[1].total_count, 15);
    assert_eq!(
        serde_json::to_value(result).unwrap(),
        json!({"lineItems": [{"totalCount": 7}, {"totalCount": 15}]})
    );
}
