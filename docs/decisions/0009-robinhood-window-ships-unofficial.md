# 0009. Robinhood's Legend window ships, disclosed as unofficial.

Accepted 2026-11-29. Amended 2026-12-17: the window is an option of the Robinhood plugin, no longer a plugin of its own.

## Context

The window reads market data from Robinhood's own web app, Legend, in a Chrome window Taji keeps and you sign in to. Robinhood publishes no such use and does not officially support it, so it can change or stop without notice. It adds push data to the Robinhood plugin, whose official MCP serves the rest.

## Decision

- The window is the `window` option of the Robinhood plugin (`robinhood-agentic`), compiled in and off until you switch it on in Connections.
- What ships is the window and nothing else: Taji holds no Robinhood token for it and sends Robinhood no request of its own through it. [The plugin's page](../../plugins/robinhood-agentic/README.md#the-robinhood-legend-window) lists what it serves; the rest comes from Robinhood's MCP.
- Everywhere a person meets it, it says it is not officially supported by Robinhood and can stop without notice: the plugin's page and the changelog.

## Alternatives

- Leave it out: it is the one push feed Robinhood has, and turning it on is opt-in.
- Ship it without saying so: a person would turn on a route that can stop without notice not knowing it.
- Ship a client that calls Robinhood's web API with your captured sign-in: it holds a token that can trade and sends Robinhood requests of Taji's own, which the window does neither.
- Keep it a plugin of its own: one provider reads Robinhood, and a refresh token works once, so the window shares the plugin's source.

## Consequences

- A change to Robinhood's Legend page can end the window's reads until it is updated; the MCP's go on.
- Your Robinhood session lives in the window's Chrome profile on disk; Taji's removal of the plugin does not end it at Robinhood.

## Held by

`the_readme_says_the_window_is_unofficial` in `plugins/robinhood-agentic/src/window/stream/tests.rs`.
