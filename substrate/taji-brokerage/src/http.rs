//! The shared pieces of an adapter's HTTP: the pool every vendor client holds
//! and its order client. No pooled client follows a redirect: reqwest re-sends
//! a POST body on 307/308 (a double order) and re-sends credentials to a host
//! never granted them, and the policy exists only on the builder. The guard for
//! orders is each adapter's `place_does_not_follow_a_redirect` test.

use std::time::Duration;

/// Above every adapter's `WARM_EVERY`, so the pool keeps the connection each
/// warm request holds open.
const POOL_IDLE: Duration = Duration::from_secs(600);
const TCP_KEEPALIVE: Duration = Duration::from_secs(30);
const CONNECT: Duration = Duration::from_secs(10);

/// `builder` holding idle connections for its adapter's warm interval; an
/// h2 stream's window sized to the link (BDP), for large bar bodies. Never
/// follows a redirect.
pub fn pooled(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    builder
        .pool_idle_timeout(POOL_IDLE)
        .tcp_keepalive(TCP_KEEPALIVE)
        .connect_timeout(CONNECT)
        .http2_adaptive_window(true)
        .redirect(reqwest::redirect::Policy::none())
}

/// A builder for an order client; the adapter adds its headers and builds.
pub fn order_client(timeout: Duration) -> reqwest::ClientBuilder {
    pooled(reqwest::Client::builder()).timeout(timeout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::method;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn a_307_on_post_is_not_followed() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(307).insert_header("Location", "/elsewhere"))
            .mount(&server)
            .await;
        let client = order_client(Duration::from_secs(5)).build().unwrap();
        let resp = client
            .post(format!("{}/orders", server.uri()))
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 307);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_pooled_client_does_not_follow_a_redirect() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(302).insert_header("Location", "/elsewhere"))
            .mount(&server)
            .await;
        let client = pooled(reqwest::Client::builder()).build().unwrap();
        let resp = client.get(server.uri()).send().await.unwrap();
        assert_eq!(resp.status(), 302);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}
