//! What [`Cboe::new`] builds asks Cboe's own host: its request, sent
//! through a loopback proxy that answers nothing, names `cdn-api.cboe.com`,
//! and nothing is dialled past the proxy. Its own binary, because it sets the
//! process's `HTTPS_PROXY`.

use std::sync::Arc;

use cboe_daily::source::Cboe;
use taji_plugin::vendor::brokerage::{DataProduct, Get, Policy, Subject};
use taji_plugin::vendor::{Source as _, VendorError};
use taji_trading::hub::Hub;
use taji_trading::hub::fake::{self, store as a_store};
use tokio::io::AsyncReadExt;

#[test]
fn new_asks_cboes_own_host() {
    let proxy = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let at = proxy.local_addr().expect("its address");
    // SAFETY: set on this binary's one test thread before any other thread
    // (the runtime's) exists or any client reads it.
    unsafe {
        std::env::set_var("HTTPS_PROXY", format!("http://{at}"));
        std::env::remove_var("NO_PROXY");
        std::env::remove_var("no_proxy");
    }
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    rt.block_on(async {
        let proxy = tokio::net::TcpListener::from_std({
            proxy.set_nonblocking(true).expect("nonblocking");
            proxy
        })
        .expect("the proxy");
        let heard = tokio::spawn(async move {
            let (mut socket, _) = proxy.accept().await.expect("one request");
            let mut head = Vec::new();
            let mut buf = [0u8; 1024];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = socket.read(&mut buf).await.expect("read");
                if n == 0 {
                    break;
                }
                head.extend_from_slice(&buf[..n]);
            }
            String::from_utf8_lossy(&head)
                .lines()
                .next()
                .map(str::to_string)
        });
        let (_tmp, store) = a_store();
        let source = Arc::new(Cboe::new());
        let hub = Hub::sourced(
            Vec::new(),
            vec![source.clone()],
            tokio::runtime::Handle::current(),
            store,
        );
        let vix: Subject = "index:$VIX".parse().expect("an index");
        let now = taji_plugin::clock::now().as_second();
        let g = Get::new(DataProduct::IndexDaily, vec![vix.clone()], now);
        let ask = fake::unit(&g, Some(&vix), &Policy::default()).expect("a unit");
        let cx = fake::cx(&hub, cboe_daily::provider());
        let refused = source.read(&cx, &ask).await;
        assert!(
            matches!(refused, Err(VendorError::Vendor(_))),
            "{refused:?}"
        );
        assert_eq!(
            heard.await.expect("joined").as_deref(),
            Some("CONNECT cdn-api.cboe.com:443 HTTP/1.1")
        );
    });
}
