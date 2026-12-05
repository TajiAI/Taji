# Manifesto

We're Kevin and Nicolena, software / hardware engineers who have traded for more than ten years, and we're AI-pilled. This is why we built Taji and where we're taking it.

If you've ever used AI to backtest a 200MA bounce or pick apart an earnings report, you know the moment of awe. The first time we put Claude on top of our brokerages and data vendors, we felt like we could compete with Ken Griffin.

Then the market opens. The idea is in a chat, the chart is in one app, the order ticket in another and the proprietary signals that you subscribe to in a third, and you're pasting screenshots of each one into Claude. The agent that just ran a hundred backtests sees whichever app you pasted last. Fully leveraging AI to go from idea to trade to management has been the most empowering thing we've done as traders, and also the most painful.

As you already know, retail loses on average.[^1][^2] Retail has historically been at a massive disadvantage in data, tooling, analysis, and experience. So we have resorted to buying confidence via services that offer: copy-trading, trust-me-bro trading signals that have no robust statistical proof, and a myriad of data subscriptions that we use with vibes rather than probabilities. Institutions operate with robust, reproducible edge that can be proven because they have decades of experience and armies of quants and analysts and engineers.

With AI, you can distill decades of learnings into a single runbook, build sophisticated real-time signals, run backtests over decades of cross-asset data, and more. You can deploy a swarm of quant and engineer agents to build systems in 1/10 the time. But a model on its own has no market data, no account and no record of what it tested yesterday. Ask one cold for a portfolio and it reaches for whatever is in the news.[^3]

Today's tools were built before any of this. Before Taji, our personal stack was:

- TradingView Premium ($70 / month)
- Brokerages: TradeStation ($0), Alpaca ($0) and Robinhood ($5 / month)
- A rotating cast of paid data services: Unusual Whales ($150 / month), Massive ($200 / month), Databento ($200 / month), FMP ($30 / month)
- Substack ($30 / month)
- Claude Code Ultra ($200 / month)

In the current retail trading ecosystem, every company builds its own castle, with its own data, its own UI and its own fee. That works if your workflow has one need. Once it has several, you're paying for multiple $100 to $300/month subscriptions, and you are the only thing connecting them. Most of these vendors now ship a connector for your agent, and each one opens a door into its own castle. Your agent gets a ring of keys and still no common ground. On top of that, many of these services sell signals that AI can now build cheaply and in the open, or proprietary formulas with no statistics you can verify.

Since then we've run thousands of backtests, deployed a handful of automated strategies and traded many events on AI-assisted statistics. Five lessons from that work became Taji:

1. **An agent is only as good as its access to data.** Hitting a brokerage API works in small doses. It doesn't scale to large backtests, and it isn't reliable in real time. So Taji puts every feed you link behind one kernel on your machine, where your agent reads it the same way you do. We also optimize the data storage and retrieval so your backtests and real-time trading are highly reliable and performant. You can't run backtests meaningfully if they take hours to run, and you can't trade profitably if your data is delayed.
2. **The analytics you used to rent, you can now build.** How often does a 2-sigma intraday move in SPX mean revert? Where does dealer gamma flip from positive to negative? Those answers used to be expensive and hidden behind a curtain. Give Claude the inputs and you get the levels, with a complete understanding of the mechanics. So in Taji an indicator is a plugin you can read, change and share, and every one the community writes raises the floor for all of us. This isn't a zero-sum game. By building in the open, we can improve everyone's portfolio.
3. **The best models earn their keep.** Fable has been significantly better than cheaper models at exploring ideas and reasoning from one experiment's results to the next direction. When capital is on the line there is a real place for the most intelligent model, and most of us can't pay API rates for it. So Taji runs on the AI subscription you already have, with no markup.
4. **Your brokerages are a treasure chest.** TradeStation has 1-minute equity bars going back to 1993. Robinhood Gold has real-time L2. Fees and fill quality differ too, and they matter as your volume grows. So Taji joins the data your accounts already include into one chart, and routes each order to the linked account that can take it for the lowest fee. You don't need to stack the same data feed subscription across multiple providers.
5. **Trust, but verify.** AI hallucinates, and bad inputs yield bad outputs. So in Taji the kernel computes every figure, you and your agent read the same numbers, and an agent's order on a live account waits for your approval unless you turn that off.

Along the way we cut nearly all of our original trading stack, ended up with more data and capability than we started with, and reduced our fees by over 50%.

Taji is the open source operating system for trading, built for you and your agent, AI-pilled from the kernel up. It is free and permissively licensed under Apache-2.0. It runs on your machine, with no account and no telemetry. Your keys are sealed on your device and go only to their own vendor. It sells no signals and resells no data.

It won't hand you an edge. There is no silver bullet that works in every regime, and we all have to keep evolving as the market changes. What Taji gives you is the desk: your data in one place, an agent that can reach all of it, and guardrails you set. It can be customized and extended to fit whatever your trading needs and styles are. The best part is that your agent does the heavy lifting, because the agent is built into every layer, not bolted on. Like Alpaca, Taji is API-first, and that pays off significantly for an agent: everything you can do in the window, your agent can do through the same API.

We've watched this happen in software and coding. Developers used to juggle disjoint tools. Now Claude, Antigravity and Codex are cohesive and a delight to use, and open source has been rebuilt around them. Trading is next. Traders are understandably secretive about their secret sauce, and you should keep yours. The plumbing under it is better built together.

We think that's how retail gets a fair chance in the arena with Ken Griffin and co.

Thanks and happy trading,

Kevin & Nicolena

[^1]: Barber, Lee, Liu and Odean, [The Cross-Section of Speculator Skill: Evidence from Day Trading](https://faculty.haas.berkeley.edu/odean/papers/day%20traders/Day%20Trading%20Skill%20110523.pdf), Taiwan, 1992 to 2006: fewer than 1% of day traders reliably profited after costs, and 87% lost money in a typical year.
[^2]: Barber and Odean, [Trading Is Hazardous to Your Wealth](https://faculty.haas.berkeley.edu/odean/Papers%20current%20versions/Individual_Investor_Performance_Final.pdf), 66,465 US households, 1991 to 1996: those that traded most earned 11.4% a year while the market returned 17.9%.
[^3]: Carlin, Israelsen and Wazzan, [AI Managed Household Portfolios: A Preliminary Report](https://ideas.repec.org/p/nbr/nberwo/35153.html), NBER working paper 35153, 2026.
