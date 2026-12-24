//! The process's one TLS crypto provider.
//!
//! The kernel's one `rustls` is built with two: `reqwest` turns on `aws-lc-rs`
//! and `taji-brokerage`'s WebSocket client, `yawc`, `ring`. With both features
//! on, rustls refuses to pick a process default and the first TLS connect that
//! asks for it panics its tokio worker. This installs one, chosen.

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
