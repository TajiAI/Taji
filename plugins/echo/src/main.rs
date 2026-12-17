//! The first process plugin (`process_gate.sh`): `echo/say {text}` answers
//! `{said}`, and the node `echo` reads the last text, which `serve` sends the
//! kernel as a `set` once the verb has answered.

#![forbid(unsafe_code)]

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use taji_sdk::Refusal;

fn main() {
    let last: Arc<Mutex<Option<String>>> = Arc::default();
    let read = last.clone();
    taji_sdk::serve(include_str!("../taji-plugin.toml"), |p| {
        p.verb("echo/say", move |_, call| {
            let Some(Value::String(text)) = call.args.get("text") else {
                return Err(Refusal::new(400, "bad_args", "`text` is a string"));
            };
            *last.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.clone());
            Ok(json!({ "said": text }))
        })
        .node("echo", move || {
            Some(json!({ "text": *read.lock().unwrap_or_else(|e| e.into_inner()) }))
        });
    })
}
