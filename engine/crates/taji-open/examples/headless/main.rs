//! Taji's kernel plus the sources `fake` and `metered-chains` and
//! `plugins/hello`, the binary `tests/headless` boots. Its sim prices
//! nothing, so a Market fills at the fake's last at any hour.

mod book;
mod chains;
mod drift;
mod fake;
mod filings;
mod live;
mod metered;
mod reference;

fn main() -> std::process::ExitCode {
    // `tests/headless` asks which sources this was built from (`build.rs`).
    if std::env::args().nth(1).as_deref() == Some("sources") {
        println!("{}", env!("TAJI_SOURCES"));
        return std::process::ExitCode::SUCCESS;
    }
    taji_trading::config::unprice_sims();
    taji_open::kernel()
        .add(fake::Fake::default)
        .add(metered::Metered::default)
        .add(hello::Hello::default)
        .run()
}
