#[derive(qubit_macros::CheckTypeScriptNames)]
struct Entry {
    #[serde(rename = "id")]
    x: String,
    id: u32,
}

#[derive(qubit_macros::CheckTypeScriptNames)]
#[serde(rename_all_fields = "camelCase")]
enum Change {
    Added {
        user_id: u32,
        #[cfg_attr(all(), serde(rename = "userId"))]
        other: String,
    },
    Edited { user_id: u32 },
}

fn main() {}
