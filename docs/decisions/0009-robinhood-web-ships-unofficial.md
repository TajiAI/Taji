# 0009. Robinhood Web ships in 0.1, disclosed as unofficial.

Accepted 2026-11-29.

## Context

`robinhood-web` reads market data from Robinhood's own web app, Legend, in a Chrome window Taji keeps and you sign in to. Robinhood publishes no such use and does not officially support it, so it can change or stop without notice. It is Taji's most important data provider.

## Decision

- `robinhood-web` is compiled into 0.1 and is off until you switch it on in Connections.
- What ships is the window and nothing else: Taji holds no Robinhood token and sends Robinhood no request of its own. It serves live 1-minute bars; history, quotes and options come from your other providers.
- Everywhere a person meets it, it says it is not officially supported by Robinhood and can stop without notice: its plugin page and the changelog.

## Alternatives

- Leave it out of 0.1: it is the most important data provider, and turning it on is opt-in.
- Ship it without saying so: a person would turn on a route that can stop without notice not knowing it.
- Ship a client that calls Robinhood's web API with your captured sign-in: it holds a token that can trade and sends Robinhood requests of Taji's own, which the window does neither.

## Consequences

- A change to Robinhood's Legend page can end the plugin's reads until it is updated.
- Your Robinhood session lives in the window's Chrome profile on disk; Taji's removal of the provider does not end it at Robinhood.

## Held by

`the_manifest_and_the_page_say_it_is_unofficial` in `plugins/robinhood-web/src/tests.rs`.
