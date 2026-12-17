//! The process's one TLS crypto provider.
//!
//! Two `reqwest`s live in the kernel's tree: `0.13` (ours, `aws-lc-rs`) and the
//! `0.12` that `polars-io`'s and `object_store 0.13`'s `cloud` reads pull in
//! (`ring`). With both rustls features on, rustls refuses to pick a process
//! default and the first TLS connect panics its tokio worker. This installs
//! one, chosen.

/// Install `aws-lc-rs` as the process's rustls provider; a second call, or one
/// after another holder installed, changes nothing.
pub fn install_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_process_has_one_provider_after_the_install_and_a_second_install_keeps_it() {
        super::install_provider();
        let first = rustls::crypto::CryptoProvider::get_default()
            .expect("a provider installed")
            .clone();
        super::install_provider();
        let second = rustls::crypto::CryptoProvider::get_default().expect("still installed");
        assert!(
            std::sync::Arc::ptr_eq(&first, second),
            "the second install replaced it"
        );
    }
}
