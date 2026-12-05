//! The seam's proof, booted by `plugin_gate.sh` through
//! `engine/crates/taji-open/examples/hello.rs`: one verb (`hello/wave`, named
//! `hello_wave`), one node (`hello`, the waves so far), one field on the
//! root (`hello_waves`), one event (a wave, posted by the verb and counted in
//! `on_event`, which frames `changed hello`), one skill line, one script
//! indicator (`hello_rsi`, the built-in RSI in TypeScript), and `enabled()`
//! off under `HELLO_OFF=1`.

#![forbid(unsafe_code)]

use std::any::Any;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use taji_plugin::{Build, Call, Cx, Emit, Manifest, Plugin, Refusal, Verb, async_trait};

/// One wave, posted by the verb, counted on the kernel's thread.
struct Waved;

struct Wave;

#[async_trait]
impl Verb for Wave {
    async fn call(&self, _call: Call, cx: &Cx) -> Result<Value, Refusal> {
        cx.post(Waved);
        Ok(json!({ "node": "hello" }))
    }
}

#[derive(Default)]
pub struct Hello {
    waves: Arc<Mutex<u64>>,
}

impl Hello {
    fn waves(&self) -> impl Fn() -> u64 + Send + Sync + 'static {
        let waves = self.waves.clone();
        move || *waves.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Plugin for Hello {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn enabled(&self) -> Result<(), String> {
        if std::env::var_os("HELLO_OFF").is_some_and(|v| v == "1") {
            Err("HELLO_OFF=1 is set".to_string())
        } else {
            Ok(())
        }
    }

    fn build(&self, b: &mut Build) {
        b.verb("hello/wave", Wave);
        let waves = self.waves();
        b.node("hello", move |_| Some(Ok(json!({ "waves": waves() }))));
        let waves = self.waves();
        b.field("", "hello_waves", move |_| Some(json!(waves())));
        b.skill("SKILL.md", include_str!("../SKILL.md"));
        b.script(
            "hello_rsi",
            include_str!("../indicators/hello_rsi.ts"),
            None,
        );
    }

    fn on_event(&self, event: &dyn Any, emit: &mut Emit) {
        if event.is::<Waved>() {
            *self.waves.lock().unwrap_or_else(|e| e.into_inner()) += 1;
            emit.changed("hello");
        }
    }
}
