//! Taji, the binary: the kernel with its plugins ([`taji_open::kernel`]).

#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    taji_open::kernel().run()
}
