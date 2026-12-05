# Sign-ins that need more than the form

## Robinhood web

`link.data["robinhood-web"]` appears once Taji has proved and sealed the sign-in; `expired: true` means it is spent: reopen the form.

## Schwab

Schwab takes the user's own Trader API – Individual app (developer.schwab.com, both products, Accounts and Trading and Market Data, `Ready For Use`): client ID, secret, and registered callback `https://127.0.0.1:<port>` (commonly `https://127.0.0.1:8182`). On macOS, the first sign-in asks once to trust Taji's certificate on that callback; if untrusted or off macOS, tell them to go past the browser warning. Sign-in lasts 7 days from code exchange (`link.venues.schwab.refresh_by_utc`; `relink` turns true a day before or on a refused refresh): reopen the form or run `taji-link schwab`, which prefill the sealed fields. If the callback page never loads, paste its URL into the sheet or `link/venue/redirect`.
