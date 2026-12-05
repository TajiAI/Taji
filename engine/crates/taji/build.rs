// Cargo does not watch a proc macro's folder, so `wire/app.rs`'s embed of `ui/dist` would
// stay as first built. A missing path makes cargo rerun every build, so a checkout that
// never built `ui/` gets an empty `ui/dist` (gitignored) to watch.
fn main() {
    let dist = std::path::Path::new("../../../ui/dist");
    std::fs::create_dir_all(dist).expect("ui/dist");
    println!("cargo:rerun-if-changed={}", dist.display());
}
