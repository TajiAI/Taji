//! Taji's kernel and the plugins compiled into it. A
//! vendor moved out of the kernel's crate is only read where a binary adds
//! it here, so every build starts from [`kernel`].

#![forbid(unsafe_code)]

/// The kernel with every plugin compiled in, in their order.
#[must_use]
pub fn kernel() -> taji::Kernel {
    let kernel = taji::Kernel::new()
        .ties(&taji_open_ties::BUILD)
        .no_adapter(taji_open_ties::NO_ADAPTER)
        .add(taji_alpaca::Plugin::default)
        .add(cboe_daily::Plugin::default)
        .add(ssga::Plugin::default)
        .add(taji_coinbase::Plugin::default)
        .add(taji_kraken::Plugin::default)
        .add(taji_bitstamp::Plugin::default)
        .add(taji_massive::Plugin::default)
        .add(taji_fred::Plugin::default)
        .add(taji_unusual_whales::Plugin::default)
        .add(taji_databento::Plugin::default)
        .add(taji_robinhood_web::Plugin::default)
        .add(taji_schwab::Plugin::default)
        .add(taji_robinhood::Plugin::default)
        .add(taji_yahoo::Plugin::default)
        .add(taji_edgar::Plugin::default)
        .add(taji_ibkr::Plugin::default)
        .add(taji_tradovate::Plugin::default)
        .add(taji_tradestation::Plugin::default)
        .add(indicators::Indicators::default)
        .add(taji_discord::Discord::default)
        .add(taji_slack::Slack::default)
        .add(taji_tailscale::Tailscale::default)
        .add(taji_webhook::Webhook::default);
    #[cfg(target_os = "macos")]
    let kernel = kernel.add(taji_imessage::IMessage::default);
    kernel
        .add(taji_openai::OpenAi::default)
        .add(taji_gemini::Gemini::default)
}
