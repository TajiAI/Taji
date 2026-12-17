//! Taji's kernel plus `plugins/hello`, the binary `plugin_gate.sh` boots.
fn main() -> std::process::ExitCode {
    taji_open::kernel().add(hello::Hello::default).run()
}
