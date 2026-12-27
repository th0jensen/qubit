#[derive(qubit_macros::CheckTypeScriptNames)]
struct Item {
    #[cfg_attr(all(), serde(rename(deserialize = "inputCount", serialize = "totalCount")))]
    count: u32,
}

#[derive(qubit_macros::CheckTypeScriptNames)]
#[serde(rename_all(serialize = "camelCase"))]
enum Event { UpdatedCount }

fn main() {}
