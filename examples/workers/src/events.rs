#[derive(Clone, serde::Serialize, qubit::ts_rs::TS)]
#[ts(crate = "qubit::ts_rs")]
struct Failure {
    code: i32,
    message: String,
}

#[derive(Clone, serde::Serialize, qubit::ts_rs::TS)]
#[ts(crate = "qubit::ts_rs")]
pub struct Event {
    close_stream: u32,
    count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    error: Option<Failure>,
}

// Both events look exactly like terminal frames on the first subscription.
#[qubit::handler(subscription)]
pub fn events(_ctx: ()) -> impl futures::Stream<Item = Event> {
    futures::stream::iter([
        Event {
            close_stream: 1,
            count: 0,
            error: None,
        },
        Event {
            close_stream: 1,
            count: 1,
            error: Some(Failure {
                code: -32603,
                message: "Internal error".into(),
            }),
        },
    ])
}
