# Manifesto

We're Kevin and Nicolena, software / hardware engineers who have traded for more than ten years, and we're as AI-pilled as can be. This is why we built Taji and where we're taking it.

"Dumb Money" is catching up to institutions. We're going to accelerate this trend.

As you already know, retail loses on average. Retail has historically been at a massive disadvantage in data, tooling, analysis, and experience. So we have resorted to buying confidence via services that offer: copy-trading, trust-me-bro trading signals that have no robust statistical proof, and a myriad of data subscriptions that we use with vibes rather than probabilities. Institutions operate with robust, reproducible edge that can be proven because they have decades of experience and armies of quants and analysts and engineers.

If you've ever used AI to backtest a 200MA bounce or pick apart an earnings report, you know the moment of awe. The first time we put Claude on top of our brokerages and data vendors, we felt like we could compete with Ken Griffin. With AI, you can distill decades of learnings into a single runbook, build sophisticated real-time signals, run backtests over decades of cross-asset data, and more. You can deploy a swarm of quant and engineer agents to build systems in 1/10 the time. Frontier models have solved or made major breakthroughs in all seven Millennium Prize Problems, so it's clear that genius-level intelligence is being democratized faster than anyone expected. This is our opportunity as retail traders to take a giant leap forward.

Then the market opens. The idea is in a chat, the chart is in one app, the order ticket in another and the proprietary signals that you subscribe to in a third, and you're pasting screenshots of each one into Claude. The agent that just ran a hundred backtests sees whichever app you pasted last. A model on its own has no market data, no account and no record of what it tested yesterday. Ask one cold for a portfolio and it reaches for whatever is in the news. Fully leveraging AI to go from idea to trade to management has been the most empowering thing we've done as traders, and also the most painful.

Today's tools were built before any of this. Before Taji, our personal stack was:

- TradingView Premium ($70 / month)
- Brokerages: TradeStation ($0), Alpaca ($0) and Robinhood ($5 / month)
- A rotating cast of paid data services: Unusual Whales ($150 / month), Massive ($200 / month), Databento ($200 / month), FMP ($99 / month)
- Substack subscriptions ($30 / month)
- Claude Code Ultra ($200 / month) + Google AI Ultra ($100 / month)

In the current retail trading ecosystem, every company builds its own castle, with its own data, its own UI and its own fee. That works if your workflow has one need. Once it has several, you're paying for multiple $100 to $300/month subscriptions, and you are the only thing connecting them. Most of these vendors now ship a connector for your agent, and each one opens a door into its own castle. Your agent gets a ring of keys and still no common ground. On top of that, many of these services sell signals that AI can now build cheaply and in the open, or proprietary formulas with no statistics you can verify.

The castles made sense once. Software was expensive, so one team built one scanner, one dashboard and one chart for a million traders, and each of us bent our trading to fit. The filters were the ones somebody else chose. The dashboard was built for the average customer, and nobody trades the average strategy.

That constraint is gone. Your agent can write a scanner in a minute, and Claude will already turn a sentence into a working app. So the question stops being which tools to subscribe to. It becomes what this strategy needs, built for it, today.

But a trading tool is not a to-do list. A dashboard drawn over the wrong numbers is a wrong answer that looks right. A signal nobody tested is the same trust-me-bro signal, now with your name on it. And code a model wrote an hour ago should never be one bug away from your account. When software is cheap, what's scarce is everything under it: the data, the correct figure, the proof, the speed, and the line between an idea and an order. That is the job of an operating system, and it is why a general app platform isn't enough for trading.

That is what we mean by an AI-native trading OS. You say what you want, your agent builds it, and underneath sits a part your agent can't get around, which owns everything that has to be right. Your phone already works this way: it runs anyone's app because the system, not the app, decides what that app can touch.

In Taji that part is the kernel, and it is what separates Taji from general AI platforms like Claude and Codex. It owns the data and [the moment each row was known](guide/market-data.md#5-the-same-bars-as-of-a-past-date), the keys, the orders, the figures, and [the test of every claim](cookbook/is-this-real.md). Your brokerages and data feeds are its drivers and [the tools your agent builds](plugins/written.md#what-does-a-write-look-like-at-work) are its apps, and an app can read the market but [can never reach your account](plugins/publish.md#5-read-the-offer). Taji is a specialized operating system for trading, and the kernel is what makes it **safe** and fast to hand to an agent.

Since we first put Claude on our accounts, we've run thousands of backtests, deployed a handful of automated strategies and traded many events on AI-assisted statistics. Five lessons from that work became Taji:

1. **An agent is only as good as its access to data.** Hitting a brokerage API works in small doses. It doesn't scale to large backtests, and it isn't reliable in real time. So Taji puts every feed you link behind one kernel on your machine, where your agent [reads it the same way you do](guide/market-data.md). We also optimize the data storage and retrieval so your backtests and real-time trading are highly reliable and performant. You can't run backtests meaningfully if they take hours to run, and you can't trade profitably if your data is delayed.
2. **The analytics you used to rent, you can now build.** How often does a 2-sigma intraday move in SPX mean revert? Where does [dealer gamma flip](cookbook/gex-profile.md) from positive to negative? Those answers used to be expensive and hidden behind a curtain. Give Claude the inputs and you get the levels, with a complete understanding of the mechanics. So in Taji [an indicator is a plugin](cookbook/agent-writes-an-indicator.md) you can read, change and share, and every one the community writes raises the floor for all of us. This isn't a zero-sum game. By building in the open, we can improve everyone's portfolio.
3. **The best models earn their keep.** Fable has been significantly better than cheaper models at exploring ideas and reasoning from one experiment's results to the next direction. When capital is on the line there is a real place for the most intelligent model, and most of us can't pay API rates for it. So Taji [runs on the AI subscription you already have](guide/agent.md#watch-a-session-reach-the-wire), with no markup. And because the intelligence is yours, Taji gets better every time your model does, without a release from us.
4. **Your brokerages are a treasure chest.** You likely have access to more data than you know. TradeStation has 1-minute equity bars going back to 1993. Robinhood Gold has real-time L2 and financials. Fees and fill quality differ too, and they matter as your volume grows. So Taji joins the data your accounts already include into one chart, and [routes each order](architecture/orders.md#which-account-does-an-order-go-to) to the linked account that can take it for the lowest fee. You don't need to stack the same data feed subscription across multiple providers.
5. **Trust, but verify.** AI hallucinates, and bad inputs yield bad outputs. So in Taji the kernel computes every figure, you and your agent read the same numbers, and [an agent's order on a live account waits for your approval](guide/trading.md#decide-what-your-agents-orders-do) unless you turn that off.

Along the way we cut nearly all of our original trading stack, ended up with more data and capability than we started with, and reduced our fees by over 50%.

Taji is the open source operating system for trading, built for you and your agent, AI-pilled from the kernel up. It is free and permissively licensed under Apache-2.0. It [runs on your machine](api/README.md#your-first-call), with no account and no telemetry. Your keys are sealed on your device and go only to their own vendor. It sells no signals and resells no data.

## Where we're taking it

It starts with a question, because it always does. *Should I hold this through earnings?* *Is this breakout real?*

Ask a model cold and you get an opinion. Taji will work it the way a desk at a fund would, with a quant who checks the sample and a risk desk that keeps an idea away from the account: how this stock has moved on its last twelve reports, what the options are pricing this time, how often it has moved further than that, and how few cases twelve really is. You won't have asked for any of it. Most of us wouldn't know to. The method is the part retail has been missing, so it will come built in: your agent will be handed the playbook along with the data, and Taji itself will run the numbers.

The answer will arrive as something you can look at, a table on your desk and a level on your chart, and you'll change it by saying so. If it was a passing question, it will be gone when you move on. If it earns a place, you'll keep it, and it will stop being an answer and become a tool: it will run on live data, follow the symbol you're on and tell you when its condition is met. Click a name in it and your agent will pick the question up from there.

Ask once, keep exploring, and you'll have an earnings desk nobody sold you: a scanner on criteria you settled on, a ranking that shows how each name earned its score, charts with the large off-exchange prints drawn on them. Most of it will be parts Taji already had. Each new piece will be a few dozen lines your agent wrote and the kernel checked, and it will wear a small label until it has been measured against history: untested. If you liked a piece better before, you'll roll it back.

The week after, a desk to day trade NQ, with dealer gamma levels and a heat map of the book. One for the morning a stock gaps, showing what days like it did. After that, one to study value stocks the way Buffett would. A desk for each strategy, where today you fit each strategy to the tools you happen to pay for.

Or you'll start from what you already use. You can already paste a screenshot into a chat with your agent in Taji. What comes next is the answer. Paste the screen you rely on today and ask for it, and Taji will first tell you what that screen needs: the parts it already has, the data you'd have to link, the piece your agent would have to write. Then it will build what it can, with the gaps marked and never faked.

And missing data will stop being the end of the road. If you pay a vendor Taji has never heard of, your agent will write the connection, and anything it didn't write will still be yours to install. Taji will show you which hosts it reaches, and you can switch it off. You'll type the key into Taji once. It will be sealed on your device, the code your agent wrote will never see it, and that code will be able to read from the vendor it named and nothing more.

Tools are the easy half. Most of us aren't professionals. When asked to design our own tools, we'd rebuild the ones we already know and skip the checks a quant never would: the base rate, the sample size, the data that wasn't known yet on the day. Great AI will challenge and teach us along the way, and Taji will back it with numbers: every signal will carry statistics the kernel measured, in plain counts, including how many versions were tried before this one, or it will say untested. That goes for our own indicators as much as anything your agent writes. If you know exactly what you want, you'll say it and get exactly that: Taji will still count and label it. And every test will be kept, so the record of what you tried, and what it showed, will be yours to look back on.

Your AI alone won't hand you a tradable edge, and neither will a desk your agent built this morning. There is no silver bullet that works in every regime, and we all have to keep evolving as the market changes. Taji pushes you toward the method, never toward a trade. What it gives you today is the desk: your data in one place, an agent that can reach all of it, and guardrails you set. What we're adding is a tested way to work a question and tools made for the trade in front of you. Everything you can do by hand will stay as fast as it is today, and your agent does the heavy lifting, because the agent is built into every layer, not bolted on. Like Alpaca, Taji is API-first, and that pays off significantly for an agent: everything you can do in the window, [your agent can do through the same API](guide/desks.md#lay-out-a-desk-over-the-wire).

We've watched this happen in software with Claude, Antigravity and Codex. Software, open source included, has rapidly been rebuilt around their workflows. Now it's trading's turn.

This is how we retail traders get a fair chance in the arena with Ken Griffin and Co.

Thanks and happy trading,

Kevin & Nicolena
