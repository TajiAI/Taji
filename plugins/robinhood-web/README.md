# Robinhood Web

Live 1-minute bars of an equity, a crypto pair and a future, read from Robinhood's Legend page in a Chrome window Taji keeps for you. It is off until you turn it on, it places no order, and Taji sends Robinhood no request of its own. It is not officially supported by Robinhood and can stop without notice.

## What you get

Live 1-minute bars of a stock (a `24h` chart included), a crypto pair and a future's front contract, one symbol at a time: the symbol your chart shows. For now that is all it serves. History, quotes, options and depth come from your other providers (Yahoo Finance needs no key). What it reads, cell by cell: [Robinhood Web coverage](../../docs/reference/coverage/robinhood-web.md).

To turn it on, you need Google Chrome and a Robinhood login:

1. Open Connections in Taji's window and switch Robinhood Web on, or have your agent set `data.robinhood-web` to `true` (`ui/settings/set`).
2. Taji opens its own Chrome window on Robinhood's sign-in within a few seconds. Sign in there once: Robinhood Web's row on Connections reads "Sign in to Robinhood in Taji's Chrome window" until you do.
3. Taji parks the window off every screen and keeps it running. Do not close it; Taji reopens it if it ends.

The window's profile is `<state dir>/robinhood-window/profile`, so the next switch on, or the next start of Taji with the switch on, needs no sign-in. Taji holds no Robinhood password, cookie or token: the session is Chrome's, in that profile ([Security](../../docs/architecture/security.md)).

Linking Robinhood Agentic is separate and untouched.

## Behaviour and limits

Measured 2026-11-06, off Robinhood's Legend page; the window's own behaviour is read off its code (`plugins/robinhood-web/src/window/mod.rs`). Labels: `M` measured, `U` inferred.

### The window

- Taji's window shows the sign-in at 80, 80 and 1280 by 900 while you are signed out, and parks at 100000, 100000 once a layout loads. It is never minimized.
- The row's words are the window's own: "Robinhood's window is starting", "Sign in to Robinhood in Taji's Chrome window", "Robinhood's window is hidden, so Taji cannot switch symbols", "Taji's Robinhood Legend layout is not in front", "Robinhood Legend changed: <why>" and "Robinhood's window closed". `down` on `data/liveness` carries them with a `state` that says who acts: `starting`, `sign_in`, `retrying` and `stopped`.
- Taji retries a closed or drifted window after 5 s, 15 s, 60 s, then every 300 s; a window ready for 600 s starts the waits over. Reopen on the row, or `link/data/reopen`, retries at once; while you are signed out it brings the window forward.
- Legend holds 8 layouts and Taji needs one of its own, so a full account stops at "Robinhood Legend holds 8 layouts: delete one, then reopen". Delete one in Legend, then Reopen.
- Taji clicks only a named layout or chart control and sends no key with Shift or Option, which every Legend trading hotkey needs.

### Bars

- `M` 2026-11-06: a live candle updates every 330 ms to 1 s, each the whole recomputed bar.
- `M` 2026-11-06: the page spells a stock `AAPL`, a crypto pair `BTC/USD:CXBITS` (USD pairs only) and a future's front continuous `/MNQ:XCME{=m,tho=false,a=m,cfmc=category}`. The continuous is the root's unadjusted series and rolls on CME's roll date.
- `M` 2026-11-06: `tho=false` keeps every session, so a stock's `24h` chart streams its extended hours.
- Taji steers the page's one 1m chart to the symbol your chart reads, one symbol at a time.

## Open

- History, quotes, option chains and depth through the window: a later release.
- A sign-out that removes the profile.

## Unlink

Switch Robinhood Web off on Connections: Taji closes its Chrome, and the provider is off. The sign-in stays in the profile; Taji's removal does not end that session at Robinhood. Robinhood's own device list does. A sign-out that removes the profile is not built yet.

## If it fails

- No Chrome window appears: install Google Chrome, then switch Robinhood Web off and on. Taji uses Chrome alone.
- "Sign in to Robinhood in Taji's Chrome window": the window is waiting for you; Reopen brings it forward.
- "Robinhood's window closed: …": the words after the colon are the supervisor's; fix what they name, then Reopen.

## References

- Robinhood Legend: https://robinhood.com/legend
- [How this plugin works](ARCHITECTURE.md)
