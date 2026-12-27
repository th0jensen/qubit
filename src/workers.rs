use crate::dispatch::{Call, Dispatch};
use jsonrpsee::{
    MethodResponse,
    types::{ErrorCode, Id},
};
use serde_json::value::RawValue;

/// Cached unary dispatch table for a Worker's HTTP fetch handler.
#[derive(Clone)]
pub struct UnaryRpc {
    pub(crate) get: Dispatch,
    pub(crate) post: Dispatch,
}

impl UnaryRpc {
    /// Execute a POST message, allowing queries and mutations. An empty string means no response body.
    pub async fn call(&self, input: &str) -> String {
        self.post.unary_message(input).await
    }

    /// Execute a GET message. Only queries can run, including in batches and notifications.
    pub async fn call_get(&self, input: &str) -> String {
        self.get.unary_message(input).await
    }
}

impl Dispatch {
    async fn unary_message(&self, input: &str) -> String {
        if input.trim_start().starts_with('[') {
            // Validate the entire batch before running any side effects.
            let Ok(entries) = serde_json::from_str::<Vec<&RawValue>>(input) else {
                return error(ErrorCode::ParseError).to_string();
            };
            if entries.is_empty() {
                return error(ErrorCode::InvalidRequest).to_string();
            }
            let mut replies = Vec::new();
            for entry in entries {
                if let Some(reply) = self.entry(entry).await {
                    replies.push(reply);
                }
            }
            if replies.is_empty() {
                String::new()
            } else {
                serde_json::to_string(&replies).expect("valid JSON-RPC responses")
            }
        } else {
            match serde_json::from_str::<&RawValue>(input) {
                Ok(entry) => self
                    .entry(entry)
                    .await
                    .map(|r| r.to_string())
                    .unwrap_or_default(),
                Err(_) => error(ErrorCode::ParseError).to_string(),
            }
        }
    }

    async fn entry(&self, raw: &RawValue) -> Option<Box<RawValue>> {
        if !raw.get().starts_with('{') {
            return Some(error(ErrorCode::InvalidRequest));
        }
        let Ok(call) = serde_json::from_str::<Call>(raw.get()) else {
            return Some(error(ErrorCode::InvalidRequest));
        };
        let expects_reply = call.id.is_some();
        let reply = self.call(call).await;
        let success = reply.is_success();
        let (json, notify, _) = reply.into_parts();
        if let Some(n) = notify {
            n.notify(success);
        }
        expects_reply.then_some(json)
    }
}

fn error(code: ErrorCode) -> Box<RawValue> {
    MethodResponse::error(Id::Null, code).into_json()
}
