//! The md socket's TLS config must not need a process-default rustls provider.
//! This binary is its own process and installs none, inside a tree that holds
//! both `aws-lc-rs` and `ring`, where rustls refuses to pick one itself.

use taji_robinhood_web::client::socket_connector;

#[tokio::test]
async fn the_md_socket_dials_without_a_process_default_provider() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        // Accepted and dropped: the TLS handshake fails, which is all this needs.
        let _ = listener.accept().await;
    });
    let dialled = tokio_tungstenite::connect_async_tls_with_config(
        format!("wss://127.0.0.1:{port}/"),
        None,
        false,
        Some(socket_connector()),
    )
    .await;
    assert!(dialled.is_err(), "nothing on the loopback speaks TLS");
}
