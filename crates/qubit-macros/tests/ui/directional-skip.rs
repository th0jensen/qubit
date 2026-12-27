#[derive(qubit_macros::CheckTypeScriptNames)]
struct Entry {
    #[serde(skip_serializing)]
    secret: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    items: Vec<u32>,
    #[cfg_attr(all(), serde(skip_deserializing))]
    computed: u32,
}

fn main() {}
