# 0009. Robinhood Web ships in 0.1, disclosed as unofficial.

Accepted 2026-11-29.

## Context

`robinhood-web` reads market data through Robinhood's web API as Robinhood's own web app does, after you sign in in your browser. Robinhood publishes no such API and does not officially support it, so it can change or stop without notice. It is Taji's most important data provider.

## Decision

- `robinhood-web` is compiled into 0.1 and linking it stays your opt-in.
- Everywhere a person meets it, it says it uses Robinhood's web API and is not officially supported by Robinhood: the link's risk line, its plugin page and the changelog.

## Alternatives

- Leave it out of 0.1: it is the most important data provider, and linking is opt-in.
- Ship it without saying so: a person would link a route that can stop without notice not knowing it.

## Consequences

- A change to the route Robinhood serves can end the plugin's reads until it is updated.

## Held by

`the_manifest_and_the_page_say_it_is_unofficial` in `plugins/robinhood-web/src/tests.rs`.
