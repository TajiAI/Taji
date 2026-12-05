//! Taji's kernel plus the source `fake`, the binary `tests/headless` boots. Its
//! sim prices nothing, so a Market fills at the fake's last at any hour.

mod book;
mod chains;
mod fake;
mod filings;
mod live;
mod reference;

fn main() -> std::process::ExitCode {
    taji_trading::config::unprice_sims();
    taji_open::kernel().add(fake::Fake::default).run()
}
