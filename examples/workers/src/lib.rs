use futures::{Stream, StreamExt, stream};
use qubit::{Router, handler, worker_handler};
use std::sync::atomic::{AtomicU32, Ordering};

#[handler(query, name = "subtract")]
async fn difference(_ctx: (), left: i32, right: i32) -> i32 {
    left - right
}

#[handler(query)]
fn echo(_ctx: (), n: i128) -> i128 {
    n
}

#[handler(subscription)]
fn samples(_ctx: (), n: u128) -> impl Stream<Item = (u128, f64)> {
    stream::iter([(n, 0.25)])
}

#[handler(mutation)]
fn greet(_ctx: (), who: String) -> String {
    format!("Hi, {who}!")
}

#[handler(mutation)]
fn increment() -> u32 {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    COUNT.fetch_add(1, Ordering::Relaxed) + 1
}

#[handler(subscription)]
async fn countdown(_ctx: (), start: u8) -> impl Stream<Item = Option<u8>> {
    stream::iter((0..=start).rev().map(Some).chain([None]))
}

#[derive(Clone)]
#[qubit::ts]
struct Reading(u8);

impl serde::Serialize for Reading {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0 == 0 {
            return Err(serde::ser::Error::custom("private sensor failure"));
        }
        serializer.serialize_u8(self.0)
    }
}

#[handler(subscription)]
fn readings(_ctx: ()) -> impl Stream<Item = Reading> {
    stream::iter([Reading(7), Reading(0), Reading(9)])
}

static ACTIVE: AtomicU32 = AtomicU32::new(0);

#[handler(query)]
fn active() -> u32 {
    ACTIVE.load(Ordering::Relaxed)
}

#[handler(subscription)]
fn watch(_ctx: ()) -> impl Stream<Item = u32> {
    struct Watch;
    impl Drop for Watch {
        fn drop(&mut self) {
            ACTIVE.fetch_sub(1, Ordering::Relaxed);
        }
    }
    let count = ACTIVE.fetch_add(1, Ordering::Relaxed) + 1;
    let guard = Watch;
    stream::iter([count]).chain(stream::once(async move {
        let _guard = guard;
        std::future::pending().await
    }))
}

pub fn router() -> Router<()> {
    Router::new()
        .nest("math", Router::new().handler(worker_handler!(difference)))
        .handler(worker_handler!(echo))
        .handler(worker_handler!(samples))
        .handler(worker_handler!(greet))
        .handler(worker_handler!(increment))
        .handler(worker_handler!(countdown))
        .handler(worker_handler!(readings))
        .handler(worker_handler!(active))
        .handler(worker_handler!(watch))
}

#[cfg(target_arch = "wasm32")]
mod worker {
    use wasm_bindgen::prelude::*;

    thread_local! {
        static RPC: qubit::UnaryRpc = super::router().as_rpc(()).into_unary();
    }

    #[wasm_bindgen]
    pub struct Session(qubit::WorkerSocket);

    #[wasm_bindgen]
    impl Session {
        #[wasm_bindgen(constructor)]
        pub fn new(send: js_sys::Function) -> Self {
            Self(RPC.with(|rpc| {
                rpc.connect(move |text| send.call1(&JsValue::UNDEFINED, &text.into()).is_ok())
            }))
        }

        pub fn message(&self, text: String) -> bool {
            self.0.message(text)
        }
    }

    #[wasm_bindgen]
    pub fn bindings() -> String {
        super::router()
            .as_codegen()
            .generate_type(qubit::TypeScript::new())
            .expect("generate Worker bindings")
    }

    #[wasm_bindgen]
    pub async fn rpc(input: String, post: bool) -> String {
        let rpc = RPC.with(Clone::clone);
        if post {
            rpc.call(&input).await
        } else {
            rpc.call_get(&input).await
        }
    }
}
