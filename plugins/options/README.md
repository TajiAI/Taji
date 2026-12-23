# Options

The Option chain pane shows the chart's underlying and gives you its option chain with a floating ticket, a strategy builder, a strategy finder, and its implied volatility and volume.

## What it needs

A provider that serves option chains: Yahoo Finance with no key, or a linked one; [data coverage](../../docs/reference/coverage/panels.md#option-chain-option-chain) lists them. The Chain mode's statistics strip also needs a linked provider that states option statistics; without one the strip is the kernel's sentence for it, with a Link to a provider that would.

## Use

1. Add the Option chain pane from the Add pane gallery or the dock.
2. Pick a mode: Chain, Strategy builder, Strategy finder, Volatility or Volume. A reopen lands on the mode you last showed.
3. Click the underlying's button to search for another symbol. The pane shows the chart's symbol (an option's underlying) until you pick one, then keeps the last one you pick.
4. On **Chain**, click an expiry's row (days to expiry, weekday, date, the implied move) to open or close its strikes. Each side shows Delta, Last, Volume, IV, Theta, Gamma, Vega and OI, scrolling sideways together around the centre's Bid, Ask, Strike, Bid, Ask. The in-the-money side is shaded and a pill marks the price between strikes. Above the table a statistics strip shows IV, IV Rank, IV Pctl, HV, P/C Vol, P/C OI, Opt Vol and OI for the underlying, and ends with `via` the providers it came from and the time. Each figure comes from the best-ranked linked provider that states it, and its tip defines it and names that provider, or the stated figures the kernel derived it from. A figure no linked provider states shows `—`, and its tip names the providers that would serve it. With no linked provider that states statistics, the strip is one line naming the providers that would, with a Link act.
5. Click a Bid to stage a sell or an Ask to stage a buy; click a second contract to make a spread, or a staged cell again to drop its leg. The order ticket floats while legs are staged: its title names the structure, each leg has ✕ (Delete leg), then Quantity, Limit price and Time in force (Good for day, Good till canceled). A spread shows Max profit, Max loss and Breakeven; the foot shows the estimated credit or cost, collateral, buying power and estimated fee. Click Submit (one contract: its side, root and right, as in "Buy SPY Call") to place it, or Cancel or ✕ to clear it. Drag the ticket by its top strip.
6. On **Strategy builder**, click Create strategy for Strategies for the underlying. Filter by Market outlook and Strategy type, then click a card (Directional, Income, Volatility, Neutral, Hedging, each with its payoff thumbnail once its legs are quoted) to stage its legs, or Build from scratch › Get started.
7. In the builder's editor, read Net cost, Max loss, Max profit, Win rate, Breakeven, Lot size and Underlying price over the payoff chart (Zoom in, Zoom out, Reset chart view). Add lines with What-if (Time shift, IV shift, Line style) and overlay one Greek. In the legs table, click Type to swap call and put or the S/L button to swap Long and Short, change Strike, Expiration or Size, and use Show leg details, Hide position or Remove position. Add position opens a strike grid of calls and puts; Adjust positions offers Set prices (Current, Best, Worst, Mid, Theo), Scale and Shift. Cancel clears the strategy. Nothing in the builder places an order.
8. On **Strategy finder**, set Prediction period, Expected price range, Strategy types, Volume, Spread width, Moneyness, Symmetric strikes and Bid-ask spread; each filter's `?` says what it means. Click a column head to sort ascending, again for descending, a third time for the finder's own order. Click a row for its Quick overview, Risk analysis, Legs details and payoff chart; Edit strategy stages its legs and opens Strategy builder.
9. On **Volatility**, pick expirations in Expiration (Reset expirations returns to the default) for the Volatility curves by strike, above the ATM IV term structure from 1W to 1Y; with none served it says so in their place.
10. On **Volume**, pick Heatmap, By expiration or By strike, then Display (Calls, Puts, Calls and puts, Sum of calls and puts), Strikes (±10, ±20, ±30 or All strikes) and, on By strike, Specific dates. Volume is today's; the interval stays on Today.

Taji models each figure the vendor leaves out (IV, a greek, Theo, a probability), and the ticket marks it "modelled by Taji": Black-76 on the future's price for an option on a future, Black-Scholes-Merton on the underlying's price for any other, with no dividends and no early-exercise premium, though an American option's Theo (every equity option's) is never below its intrinsic value. The rate is fixed when Taji is built: `RISK_FREE` in `substrate/taji-brokerage/src/option_model.rs`, 4.34%, the 3-month Treasury rate of 2026-11-25. While an index is shut and its options trade (SPX overnight), the price and figures of the chain, the ticket and the payoff are at the index price calls and puts imply together, the vendor's own figures dropped; where no strike has both a call and a put quoted, they are empty. A VIX option's model needs the VIX future of its expiry, so it shows the vendor's figures alone.

Create strategy in the editor, Rename, Take a snapshot, Settings… and Maximize chart are disabled with "Not available in Taji".

## Reads

The chain's reads are [Option chain](../../docs/reference/coverage/panels.md#option-chain-option-chain). Its first paint is the `option-chain` row of [First paint](../../docs/reference/coverage/panels.md#first-paint).

## If it fails

- A listing no source serves says "The option chain is not served by your linked providers", the kernel's reason and the unlinked providers that would serve it.
- A refused expiry, preset, payoff, finder or surface read shows the kernel's words in its place; a refused expiry leaves the others drawn.
- While the stage loads, the chain's quotes and the builder's writes are disabled with "Paper or Live is still loading"; with no account at the stage that trades options, the builder's controls are disabled with "No paper account trades option" (or live).
- A staging or ticket write the kernel refuses is reported under it in the kernel's words; Submit stays disabled while the ticket cannot send, saying why.
- A preset card the chain lists no strikes for, or that holds shares, is disabled with the kernel's note.
- With indicative prices, the pane says "Indicative prices, not the market".
- With nothing to show: "No expiries listed for", "No strikes listed", "No strategies for … under these filters", "No implied volatility for … on this expiry", "No volume for … today".
