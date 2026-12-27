use std::collections::BTreeMap;

#[derive(qubit_macros::CheckTypeScriptNames)]
struct Flags {
    #[serde(flatten)]
    entries: BTreeMap<bool, u64>,
}

#[derive(qubit_macros::CheckTypeScriptNames)]
struct Labels {
    #[cfg_attr(all(), serde(flatten))]
    entries: std::collections::BTreeMap<u64, String>,
}

fn main() {}
