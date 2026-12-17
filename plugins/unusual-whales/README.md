# Unusual Whales

Options data from Unusual Whales on your own API plan: the day's option tape, each underlying's chain with its greeks and open interest, and daily implied volatility, call and put volume and open interest. It feeds option flow, GEX and the options panes.

## Before you link

You need an Unusual Whales API plan and its token. Unusual Whales is data only: the token places no orders and reads no account.

### Access

- One static token, a UUID, sent as `Authorization: Bearer <token>`; no OAuth, expiry or refresh. Create and manage tokens at https://unusualwhales.com/dashboard/api (P, docs home, 2026-12-11).
- API plans on the pricing page (P, [pricing](https://unusualwhales.com/public-api), 2026-12-11; prices can change): API Options Starter $99 a month, 25,000 requests a month, 1 year of history, no GEX routes; API Basic $150, unlimited requests, 3 at once, 2 years; API Advanced $375, the same limits plus the WebSocket, which live option flow needs, and more route groups. A new API subscriber gets a 7-day trial; while it runs, a request for a day more than 30 days back is a 403.
- Personal, non-professional use only: you may not share the token or its data, derived data included ([API terms acknowledgement](https://unusualwhales.com/api-terms-of-service), 2026-12-11). Anyone registered with the SEC, CFTC, a state securities agency or an exchange needs an enterprise licence.
- Index prices (`SPX`, `NDX`, `RUT`, `VIX`) need Cboe approval on your Unusual Whales account.

## Link

Start `unusual-whales` from Connections in the window, or run `taji link unusual-whales`. It takes the API token, which Taji seals in the vault.

### Linking

| Step | URL | Needs (`yours`?) |
|---|---|---|
| `plan` | https://unusualwhales.com/public-api | `yours` (account, plan and payment) |
| `token` | https://unusualwhales.com/dashboard/api | none once signed in (create a token if none is listed, copy it) |

The form's labels are not sourced from the vendor: the pricing page and the dashboard were read as text, not walked signed in.

## What you get

Three reads, each on the token's own plan: option flow (the day's option tape, and live on Advanced), option chains (every listed contract with its NBBO, last price, volume, open interest, IV and greeks) and equity IV statistics. What it serves, cell by cell: [Unusual Whales coverage](../../docs/reference/coverage/unusual-whales.md).

- Live option flow (`hold`, or a `/ws/market` stream) needs **API Advanced**: a token on a lower plan is refused at the socket's upgrade, and the ask moves to the next provider that streams option flow. Each print arrives as Unusual Whales sends it and Taji classes its side; prints during a reconnect are not redelivered.
- Option flow answers prints of the **latest trading day** only. Taji pages the tape back from `min(to, now)`, drops canceled prints and answers up to 20,000 prints a root, then marks the answer `clamped`. An older day is not Unusual Whales': the ask falls through to Massive or Databento.
- A chain is every contract listed, 500 a page, as of now or, for a past day, that day's end of day. For `SPX`, `NDX`, `RUT` and `VIX` Taji asks the weekly root (`SPXW`, `NDXP`, `RUTW`, `VIXW`) too and merges by contract. The chain also carries its underlying's spot: `stock-state` `close` for the present, else `ohlc/1d` for that day's regular-session close. An index without Cboe approval answers 422 or null, and its chain carries no spot.
- Statistics are, a day each, an `iv` row (the year to the ask, from `iv-rank`) and `call_volume`, `put_volume`, `call_oi` and `put_oi` rows (from `options-volume`, up to 500 days, each placed by its `date` and kept inside the ask's span; a point ask is the latest day). A statistics read makes both calls, and a refusal of either refuses it. Taji derives IV rank, percentile and the put/call ratios itself, so Unusual Whales' own `iv_rank_1y` is read by nothing. An index (`$SPX`) has no statistics here: UW keeps `SPX` and `SPXW` volume apart, and summing them is not built.
- GEX, max pain and exposure are computed by the kernel off the chain, never taken from Unusual Whales' own figures.

Nothing is stored: Unusual Whales' terms say to delete stored or cached data on termination, which Taji cannot see, so each read asks again.

## Behaviour and limits

Nothing here is measured: no key has run against Unusual Whales yet. Every entry is from the vendor's pages and OpenAPI document, read 2026-12-11, and carries `P` (the vendor's own page) or `D` (its OpenAPI document). A live run of `plugins/unusual-whales/tests/live.rs` with a key (`ARCHITECTURE.md` § Testing) is what would add `M` entries.

### Transport and limits

- Base `https://api.unusualwhales.com`; every route is under `/api/` and there is no version segment (P, docs home).
- No per-minute cap. Unusual Whales holds 3 requests in flight per account on API Basic and Advanced, 5 on Startup; over it, a 429 `concurrent_limit_exceeded` whose rejected request does not count (P, [conventions](https://api.unusualwhales.com/docs/conventions.md)). Taji's gate holds 3 calls.
- A capped plan (Starter 25,000 a month, Startup 160,000 a day) answers 429 `daily_request_limit_hit` until reset; daily counts reset at 8 PM New York (P, conventions). Starter's concurrency is not stated.
- A 429 carries no documented `Retry-After` (P). Taji never resends one: it holds the token's budget 1 s, or until the next 8 PM New York on `daily_request_limit_hit`, and refuses calls unsent meanwhile.
- A 5xx, a timeout or a failed connect is resent up to five times; a 503 naming `Retry-After` is not.
- `x-uw-token-req-limit` and `x-uw-daily-req-count` appear on capped tokens only and not on a 429 (P). Where a response carries both, Taji sets the token's budget to that cap and the remainder, until the next 8 PM New York, and refuses calls unsent once none remains. The budget's `requests` scope then reports the cap with a `venue` basis; its `used` counts this process's requests, not UW's day count. Starter's window is monthly from a billing anchor no header names, so a Starter token is paced as daily: at worst one refused request a day once its month is spent. A token with neither header (Basic, Advanced) stays unbounded.

### Errors

- 401 is a token Unusual Whales does not accept; a token that is not a UUID is 401 `malformed_token` (P, [errors](https://api.unusualwhales.com/docs/errors.md)). The link check refuses it in Unusual Whales' words.
- 403 `api_feature_access_required`, `advanced_tier_required`, `historic_data_access_missing`, `missing_access`, `route_not_permitted` or `*_scope_required` is the plan's refusal of that route (P).
- 400 `historical_data_not_supported` is a tape cursor before the latest trading day; 422 is an index's quote or bars, or an unknown ticker (P, D). Both answer "none here" so the hub asks the next provider.
- An empty `data` on a 200 is an empty answer, not an error (P).

### Data

- Prices, IV, greeks and premiums arrive as decimal strings, some greeks as JSON numbers, any of them null; counts are integers (P, D).
- Timestamps are UTC, `YYYY-MM-DD HH:MM:SS UTC` or ISO 8601; `date` fields are New York trading dates (P).
- A chain's NBBO updates at most once a second per contract and, for a past `date`, is the end-of-day NBBO; greeks update separately and most fields are as of `last_tape_time` (P, D).
- Open interest restates the next morning; IV rank is final only after the close (P, [data timeliness](https://api.unusualwhales.com/docs/conventions.md)).
- `option-trades` is real time from OPRA with a `force_15_min_delay` filter, so a delayed plan may exist; whether any plan is delayed is not stated (P, D). A print states no multiplier or delay, so Taji leaves both unset.
- Weekly roots: Unusual Whales stores `SPXW`, `NDXP`, `RUTW` and `VIXW` apart from their index (stated on `options-volume`; not confirmed on the tape or contracts routes), so both roots are asked and merged (P).
- `UW-CLIENT-API-ID`: only Unusual Whales' agent skill file says to send it; the OpenAPI document and docs never do, so Taji does not (P).

### Not read

Unusual Whales also offers routes, plans and channels Taji does not read; each is in [Offered, not read](ARCHITECTURE.md#offered-not-read).

### Terms

P = https://unusualwhales.com/api-terms-of-service and https://unusualwhales.com/terms, read 2026-12-11.

- The self-serve API is "strictly for personal use by non-professional subscribers"; "Redistribution of data includes the distribution of derived data".
- Banned: sharing or publishing data or derived data with third parties, sharing tokens, circumventing rate limits, building a competing product.
- On termination you "must cease all use of the API and Data and delete any stored or cached Data". The conventions page says you may keep API data "for personal or internal purposes, including after you cancel"; the two conflict, and Taji follows the stricter and keeps nothing.
- No SLA: data may be "delayed, incomplete, or inaccurate". Unusual Whales may throttle, suspend or revoke at any time.

## Open

- Every figure above: no live run yet, so no `M` entry.
- Whether `option-contracts` and `option-trades` for `SPX` already include `SPXW`; if so the second root is redundant. With a key, `cargo test -p taji-unusual-whales --test live -- --ignored --test-threads=1 spx_option_contracts_name_their_roots --nocapture` prints the OSI roots `option-contracts` for `SPX` lists (it pages the whole chain, so many requests): `{"SPX", "SPXW"}` means that route already holds the weeklies and the second root there is redundant; `{"SPX"}` alone means it is needed. It asserts nothing on the set.
- Whether a plan serves a delayed tape, and any `Retry-After` on a 429.
- Starter's monthly window anchor and its concurrency; neither is in a header or a doc.
- Whether the WebSocket is on API Basic (the pricing text and the docs disagree); every route in `ARCHITECTURE.md` § Offered, not read is unbuilt.
- Whether the socket accepts Taji's permessage-deflate offer, and how it refuses a token below Advanced: nothing has run against it yet.
- The terms' conflict on keeping data after cancelling.

## References

- API docs and OpenAPI document: https://api.unusualwhales.com/docs, https://api.unusualwhales.com/api/openapi (fetched 2026-12-11)
- Conventions and errors: https://api.unusualwhales.com/docs/conventions.md, https://api.unusualwhales.com/docs/errors.md (fetched 2026-12-11)
- Plans: https://unusualwhales.com/public-api (fetched 2026-12-11)
- Terms: https://unusualwhales.com/api-terms-of-service, https://unusualwhales.com/terms (fetched 2026-12-11)
- How the plugin works and why: [Unusual Whales: how it works](ARCHITECTURE.md)
