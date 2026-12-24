# taji-yahoo's only Python: yfinance's calls, answered as plain dicts of str, int, float and None (`bars`, `page`: JSON text).
# Line cites are yfinance 1.9.0, the lock's pin.
import datetime
import json
import math
import re
import warnings

import taji
import yfinance
from yfinance.calendars import _CALENDAR_URL_ as CALENDAR_URL, PREDEFINED_CALENDARS, CalendarQuery
from yfinance.const import _QUERY1_URL_ as QUERY1_URL
from yfinance.data import YfData
from yfinance.exceptions import YFRateLimitError


def _catch_rate_limit(fn):
    def wrapped(*args, **kwargs):
        try:
            return fn(*args, **kwargs)
        except YFRateLimitError as exc:
            raise RuntimeError(f"TAJI_RATE_LIMITED: {exc}") from exc
    return wrapped

# pandas 3.1's deprecations of yfinance's own calls, one stderr block per frame otherwise.
warnings.filterwarnings("ignore", module="yfinance")

DAY, HOUR = 86_400, 3_600
# scrapers/history.py:320 and Yahoo's refusals: 1m reaches 30 days back, asked 7 days a request (yfinance's
# own window is 8); 5m and 30m reach 60 days (61 refuses), and 59 days is one request. 60m reaches 730 days
# (scrapers/history.py:324); 4h is no yfinance word, Yahoo answers it, and its reach is taken as 60m's.
REACH = {"1m": 30 * DAY, "5m": 60 * DAY, "30m": 60 * DAY, "60m": 730 * DAY, "4h": 730 * DAY}
PIECE = {"1m": 7 * DAY, "5m": 60 * DAY, "30m": 60 * DAY, "60m": 365 * DAY, "4h": 365 * DAY}

# `info` key -> the answer's key, numbers as float.
NUMBERS = {
    "marketCap": "market_cap",
    "trailingPE": "pe",
    "priceToBook": "pb",
    "trailingEps": "eps_ttm",
    "beta": "beta",
    "sharesOutstanding": "shares_outstanding",
    "floatShares": "float_shares",
    "fiftyTwoWeekHigh": "high_52w",
    "fiftyTwoWeekLow": "low_52w",
    "averageVolume10days": "avg_volume_10d",
    "averageVolume": "avg_volume_3m",
    "dividendYield": "dividend_yield",
    "dividendRate": "dividend_rate",
}
# `info` key -> the answer's key, as int.
INTEGERS = {
    "exDividendDate": "ex_dividend_utc",
    "earningsTimestampStart": "earnings_utc",
    "fullTimeEmployees": "employees",
    "priceHint": "price_hint",
}
# `info` key -> the answer's key, as text.
WORDS = {
    "longName": "name",
    "shortName": "short_name",
    "quoteType": "quote_type",
    "exchange": "exchange",
    "currency": "currency",
    "sector": "sector",
    "industry": "industry",
    "longBusinessSummary": "summary",
    "website": "website",
    "city": "city",
    "state": "state",
    "country": "country",
}


def init(cache_dir):
    yfinance.set_tz_cache_location(cache_dir)


# The calls `page` answers; `bars` makes its own pages.
PAGES = ("info", "actions", "earnings", "calendar", "open_interest", "statements", "search", "news",
         "screen", "listings", "shorts", "analyst", "estimates", "ratings", "expiries", "chain")


@_catch_rate_limit
def page(name, args):
    # `name`(*args) answered as JSON text, the raw answer the hub keeps; `request` is the call as made.
    if name not in PAGES:
        raise ValueError(f"no page {name}")
    call, args = globals()[name], json.loads(args)
    params = dict(zip(call.__code__.co_varnames[:call.__code__.co_argcount], args))
    return json.dumps({"request": [{"method": "yfinance", "url": name, "params": params}],
                       "answer": call(*args)})


def number(v):
    # Yahoo answers "Infinity" for some ratios; a bool is no number.
    if isinstance(v, bool) or not isinstance(v, (int, float)) or not math.isfinite(v):
        return None
    return float(v)


def integer(v):
    return int(v) if number(v) is not None else None


def word(v):
    return v.strip() if isinstance(v, str) and v.strip() else None


def cell(v):
    # A frame's numpy scalar as Python's: numpy's int64 is no int.
    return number(v.item() if hasattr(v, "item") else v)


def ceo(officers):
    # Yahoo's officers are dicts of strings; anything else is no CEO, never a failed row.
    for o in officers if isinstance(officers, list) else []:
        if not isinstance(o, dict):
            continue
        title = o.get("title")
        title = title.lower() if isinstance(title, str) else ""
        if "ceo" in re.split("[^a-z]+", title) or "chief executive officer" in title:
            name = o.get("name")
            return name if isinstance(name, str) else None
    return None


def midnight(day):
    return int(datetime.datetime(day.year, day.month, day.day, tzinfo=datetime.UTC).timestamp())


def utc_day(at):
    return datetime.datetime.fromtimestamp(at, datetime.UTC).date()


def session(ticker):
    # The current regular session's end and its local day's midnight UTC (ticker.py:342, utils.py:965).
    try:
        end = ticker.history_metadata["currentTradingPeriod"]["regular"]["end"]
        return int(end.timestamp()), midnight(end.date())
    except (KeyError, TypeError, AttributeError):
        return None, None


def settled(ticker, session_end, session_day):
    # {day's midnight UTC: close}: the chart's `regularMarketPrice` as the close of its `regularMarketTime`'s
    # session once that session has ended (a day before the current one, or the current one past its end).
    md = ticker.history_metadata
    price, at = number(md.get("regularMarketPrice")), md.get("regularMarketTime")
    if price is None or not hasattr(at, "date") or session_day is None:
        return {}
    day = midnight(at.date())
    return {day: price} if day < session_day or taji.now() >= session_end else {}


def candle(row):
    # (open, high, low, close, volume), a price Yahoo lacks None; a row of zeros lacks them all.
    ohlc = [cell(row.get(k)) for k in ("Open", "High", "Low", "Close")]
    return (*(ohlc if any(ohlc) else [None] * 4), cell(row.get("Volume")) or 0.0)


def hour_of(at, hours, halves):
    # The hour `at` of `hours` built from its 30m rows in `halves`, None where one lacks a price. Its
    # second half is one of them unless the session ends first: neither it nor the next hour is listed.
    second = at + HOUR // 2
    parts = [halves.get(at)] + [halves.get(second)] * (second in halves or at + HOUR in hours)
    if any(part is None or None in part for part in parts):
        return None
    opens, highs, lows, closes, volumes = zip(*parts)
    return opens[0], max(highs), min(lows), closes[-1], sum(volumes)


@_catch_rate_limit
def bars(symbol, interval, start, end, prepost):
    # history(auto_adjust=False): Close split-adjusted, Adj Close not read; rounding=True rounds to
    # priceHint (scrapers/history.py:726); prepost adds 04:00-09:30 and 16:00-20:00 New York minutes.
    # A day is its exchange-local date (scrapers/history.py:609); a day's row has no Close until Yahoo
    # settles it, so takes Yahoo's own close once its session has ended (`settled`), else is no bar yet.
    # An hour Yahoo lists with no price (`keepna`: yfinance drops it) is built from its 30m rows within
    # their reach (`hour_of`), else is no bar.
    # Answered as JSON text, the raw answer the hub keeps; `request` is each history call as made.
    ticker = yfinance.Ticker(symbol)
    common = {"auto_adjust": False, "actions": False, "rounding": True, "prepost": prepost,
              "keepna": interval == "60m"}
    request = []

    def history(size, first, last):
        asked = {"start": first, "end": last, "interval": size, **common}
        request.append({"method": "yfinance", "url": "Ticker.history", "params": {"symbol": symbol, **asked}})
        return ticker.history(**asked)

    frames = []
    if interval == "1d":
        last = utc_day(end - 1) + datetime.timedelta(days=1)
        frames.append(history(interval, utc_day(start).isoformat(), last.isoformat()))
    else:
        at = max(start, int(taji.now()) - REACH[interval] + 60)
        while at < end:
            frames.append(history(interval, at, min(at + PIECE[interval], end)))
            at += PIECE[interval]
    session_end, session_day = session(ticker) if frames else (None, None)
    closed = settled(ticker, session_end, session_day) if interval == "1d" and frames else {}
    hint = ticker.history_metadata.get("priceHint") if frames else None
    rows = {}
    for frame in frames:
        for stamp, row in frame.iterrows():
            at = midnight(stamp.date()) if interval == "1d" else int(stamp.timestamp())
            if None not in rows.get(at, (None,)):
                continue  # a stamp's first priced row
            *prices, close, volume = candle(row)
            rows[at] = (*prices, closed.get(at) if close is None else close, volume)
    empty = [at for at, row in rows.items() if None in row and at > taji.now() - REACH["30m"] + 60]
    if interval == "60m" and empty:
        frame = history("30m", min(empty), max(empty) + HOUR)
        halves = {int(stamp.timestamp()): candle(row) for stamp, row in frame.iterrows()}
        rows |= {at: hour_of(at, rows, halves) or rows[at] for at in empty}
    out = [dict(zip(("time", "open", "high", "low", "close", "volume"), (at, *row)))
           for at, row in rows.items() if None not in row]
    return json.dumps({"request": request, "bars": out, "price_hint": integer(hint),
                       "session_end": session_end, "session_day": session_day})


def actions(symbol):
    # Ticker.dividends and .splits (ticker.py:149, :157): period max, each at 09:30 local on its
    # ex-date; a dividend split-adjusted by every later split, a split its new shares per old.
    ticker = yfinance.Ticker(symbol)
    # An unknown symbol's series are None.
    rows = lambda series, key: [{"day": stamp.date().isoformat(), key: cell(v)}
                                for stamp, v in (series.items() if series is not None else [])
                                if cell(v) is not None]
    dividends, splits = rows(ticker.dividends, "amount"), rows(ticker.splits, "ratio")
    currency = ticker.history_metadata.get("currency") if dividends or splits else None
    return {"dividends": dividends, "splits": splits,
            "currency": currency if isinstance(currency, str) else None}


def earnings(symbol):
    # Ticker.get_earnings_dates (base.py:820), scraped from the calendar page: at most 100, newest
    # first, each at the page's rounded hour in New York ("at 4 PM EDT"): before 9 is bmo, from 16 amc.
    # Ticker.calendar (scrapers/quote.py:943, quoteSummary calendarEvents) carries the next report's
    # `Revenue Average`, set on the row dated its first `Earnings Date`.
    ticker = yfinance.Ticker(symbol)
    frame = ticker.get_earnings_dates(limit=100)
    calendar = ticker.calendar or {}
    dates = calendar.get("Earnings Date") or []
    next_day = dates[0].isoformat() if dates else None
    out = []
    for stamp, row in (frame.iterrows() if frame is not None else []):
        local = stamp.tz_convert("America/New_York")
        timing = "bmo" if local.hour < 9 else "amc" if local.hour >= 16 else None
        day = local.date().isoformat()
        revenue = cell(calendar.get("Revenue Average")) if day == next_day else None
        out.append({"day": day, "timing": timing, "revenue_estimate": revenue,
                    "estimate": cell(row.get("EPS Estimate")), "actual": cell(row.get("Reported EPS")),
                    "surprise_pct": cell(row.get("Surprise(%)"))})
    return out


def new_york(stamp):
    # A frame's instant in New York, a naive one as is; None for NaT, which is unequal to itself.
    if stamp is None or stamp != stamp or not hasattr(stamp, "date"):
        return None
    return stamp.tz_convert("America/New_York") if stamp.tzinfo else stamp


# The calendar's `Timing` (calendars.py:269): BMO and AMC; TAS and TNS (measured 2026-10-27) say neither.
TIMING = {"BMO": "bmo", "AMC": "amc"}


def market_earning(row):
    local = new_york(row.get("Event Start Date"))
    if local is None:
        return None
    return {"day": local.date().isoformat(), "timing": TIMING.get(row.get("Timing")),
            "estimate": cell(row.get("EPS Estimate")), "actual": cell(row.get("Reported EPS")),
            "surprise_pct": cell(row.get("Surprise(%)"))}


def market_split(row):
    # `Share Worth` new shares for `Old Share Worth` old, payable on its New York date.
    local = new_york(row.get("Payable On"))
    old, new = cell(row.get("Old Share Worth")), cell(row.get("Share Worth"))
    if local is None or not old or not new:
        return None
    return {"day": local.date().isoformat(), "old": old, "new": new}


def ipo(row):
    def day(key):
        local = new_york(row.get(key))
        return local.date().isoformat() if local is not None else None

    return {"company": word(row.get("Company")), "exchange": word(row.get("Exchange")),
            "filed": day("Filing Date"), "amended": day("Amended Date"), "listing": day("Date"),
            "price_low": cell(row.get("Price From")), "price_high": cell(row.get("Price To")),
            "offer_price": cell(row.get("Price")), "shares": cell(row.get("Shares")),
            "currency": word(row.get("Currency")), "deal_type": word(row.get("Action"))}


def days(start, end):
    # Each date from `start` up to `end` beside the next, `YYYY-MM-DD`: a calendar query's one day.
    first = datetime.date.fromisoformat(start)
    span = (datetime.date.fromisoformat(end) - first).days
    return [((first + datetime.timedelta(days=i)).isoformat(),
             (first + datetime.timedelta(days=i + 1)).isoformat()) for i in range(span)]


def calendar(kind, start, end, offset, limit):
    # One page of the market's `kind` calendar from `start` to `end` (Calendars, calendars.py:169):
    # how many rows Yahoo answered, then each with its ticker (none without one), a repeat once.
    # filter_most_active is off: yfinance drops it on any offset (calendars.py:418).
    cal = yfinance.Calendars(start=start, end=end)
    get, row_of = {
        "earnings": (lambda: cal.get_earnings_calendar(filter_most_active=False, limit=limit,
                                                       offset=offset), market_earning),
        "splits": (lambda: cal.get_splits_calendar(limit=limit, offset=offset), market_split),
        "ipos": (lambda: cal.get_ipo_info_calendar(limit=limit, offset=offset), ipo),
    }[kind]
    frame = get()
    out = []
    for symbol, row in frame.iterrows():
        got = row_of(row) if word(symbol) else None
        if got is not None and (symbol, got) not in out:
            out.append((symbol, got))
    return len(frame), out


def expiries(symbol):
    # Ticker.options (ticker.py:328) alone: the listing, no chain fetched.
    return list(yfinance.Ticker(symbol).options)


def chain(symbol, first, last):
    # Ticker.options (ticker.py:328), then option_chain per expiry inside [first, last]
    # (ticker.py:88, its columns at :66); the underlying's quote rides on each chain.
    ticker = yfinance.Ticker(symbol)
    expiries = list(ticker.options)
    rows, spot = [], None
    for expiry in (e for e in expiries if first <= e <= last):
        got = ticker.option_chain(expiry)
        spot = spot if spot is not None else number((got.underlying or {}).get("regularMarketPrice"))
        for frame in (got.calls, got.puts):
            for _, row in frame.iterrows():
                traded = row.get("lastTradeDate")
                rows.append({"contract": row.get("contractSymbol"),
                             "last_trade": int(traded.timestamp()) if hasattr(traded, "timestamp") else None,
                             "last": cell(row.get("lastPrice")), "bid": cell(row.get("bid")),
                             "ask": cell(row.get("ask")), "volume": integer(cell(row.get("volume"))),
                             "open_interest": integer(cell(row.get("openInterest"))),
                             "iv": cell(row.get("impliedVolatility"))})
    return {"expiries": expiries, "spot": spot, "rows": rows}


def open_interest(symbol):
    # Ticker.info's `openInterest` (a future's or an option's, the chain row's figure), as of now:
    # Yahoo dates it nowhere, and states no settlement (`previousClose` differs across info and fast_info).
    return integer(yfinance.Ticker(symbol).info.get("openInterest"))


def statements(symbol, kind):
    # Ticker.get_income_stmt, get_balance_sheet, get_cash_flow (base.py:470, :499, :526) unpretty:
    # Yahoo's line keys, a column per period end, newest first; a line Yahoo leaves blank is absent.
    ticker = yfinance.Ticker(symbol)
    read = {"income": ticker.get_income_stmt, "balance": ticker.get_balance_sheet,
            "cash_flow": ticker.get_cash_flow}[kind]

    def periods(freq):
        frame = read(pretty=False, freq=freq)
        return [{"end": end.date().isoformat(),
                 "lines": {k: cell(v) for k, v in frame[end].items() if cell(v) is not None}}
                for end in frame.columns]

    annual, quarterly = periods("yearly"), periods("quarterly")
    # The reporting currency (Ticker.info's financialCurrency, quoteSummary), which the frames do not carry: TM JPY.
    currency = ticker.info.get("financialCurrency") if annual or quarterly else None
    return {"annual": annual, "quarterly": quarterly,
            "currency": currency if isinstance(currency, str) else None}


def search(text, limit):
    # yf.Search(...).quotes (search.py:31, :127): Yahoo's symbol, quote type, names and venue.
    out = []
    for q in yfinance.Search(text, max_results=limit, news_count=0, lists_count=0).quotes:
        field = lambda k: q.get(k) if isinstance(q.get(k), str) else None
        if field("symbol") and field("quoteType"):
            out.append({"symbol": field("symbol"), "kind": field("quoteType"),
                        "name": field("longname") or field("shortname"), "exchange": field("exchDisp")})
    return out


@_catch_rate_limit
def quotes(symbols):
    # One v7/finance/quote request for the list, the call Ticker.info adds to its quote summary
    # (scrapers/quote.py:726), on yfinance's session and crumb (data.py:522); a symbol Yahoo lists
    # none of is left out. 503 symbols answered in 0.26 s (measured 2026-12-03).
    raw = YfData().get_raw_json(f"{QUERY1_URL}/v7/finance/quote",
                                params={"symbols": ",".join(symbols), "formatted": "false"})
    out = []
    for q in (raw.get("quoteResponse") or {}).get("result") or []:
        if not word(q.get("symbol")):
            continue
        source = q.get("quoteSourceName")
        out.append({"symbol": word(q.get("symbol")),
                    "last": number(q.get("regularMarketPrice")), "time": integer(q.get("regularMarketTime")),
                    "bid": number(q.get("bid")), "ask": number(q.get("ask")),
                    "bid_size": number(q.get("bidSize")), "ask_size": number(q.get("askSize")),
                    "delayed_by": integer(q.get("exchangeDataDelayedBy")),
                    "source": source if isinstance(source, str) else None,
                    "price_hint": integer(q.get("priceHint")),
                    "prev_close": number(q.get("regularMarketPreviousClose")),
                    "change": number(q.get("regularMarketChange")),
                    "change_pct": number(q.get("regularMarketChangePercent")),
                    "open": number(q.get("regularMarketOpen")), "high": number(q.get("regularMarketDayHigh")),
                    "low": number(q.get("regularMarketDayLow")), "close": number(q.get("regularMarketPrice")),
                    "volume": integer(q.get("regularMarketVolume"))})
    return out


def news(symbol, limit):
    # yf.Search(...).news (search.py:31, :132): Ticker.news posts to /xhr/ncp, which answers 404 (measured
    # 2026-10-27). Yahoo answers 0 stories to news_count 50 and about three in four of a smaller count, so
    # ask 25 at most; keep the stories that tag the symbol.
    out = []
    for n in yfinance.Search(symbol, max_results=1, news_count=min(limit, 25), lists_count=0).news:
        field = lambda k: n.get(k) if isinstance(n.get(k), str) and n.get(k) else None
        related = [t for t in n.get("relatedTickers", []) if isinstance(t, str)]
        resolutions = [r for r in (n.get("thumbnail") or {}).get("resolutions", []) if isinstance(r, dict)]
        original = next((r.get("url") for r in resolutions if r.get("tag") == "original"), None)
        at = integer(n.get("providerPublishTime"))
        if field("uuid") and field("title") and symbol in related and at:
            out.append({"id": field("uuid"), "title": field("title"), "publisher": field("publisher"),
                        "url": field("link"), "time": at, "kind": field("type"),
                        "image_url": original if isinstance(original, str) else None,
                        "symbols": related})
    return out


def info(symbols):
    out = []
    for symbol in symbols:
        raw = yfinance.Ticker(symbol).info
        row = {"symbol": symbol, "ceo": ceo(raw.get("companyOfficers"))}
        row.update({k: number(raw.get(y)) for y, k in NUMBERS.items()})
        row.update({k: integer(raw.get(y)) for y, k in INTEGERS.items()})
        tz = raw.get("exchangeTimezoneName")
        row["time_zone"] = tz if isinstance(tz, str) else None
        front = raw.get("underlyingSymbol")
        row["underlying_symbol"] = front if isinstance(front, str) else None
        row.update({k: word(raw.get(y)) for y, k in WORDS.items()})
        out.append(row)
    return out


@_catch_rate_limit
def economic(first, last, countries, offset):
    # One page of Calendars.get_economic_events_calendar (calendars.py:473): the body _get_data
    # builds (calendars.py:228), countries one more `or` operand (Yahoo refuses a nested `and`),
    # posted through its YfData (:245). Cells are read off the raw rows by column id, as Yahoo's
    # text: _cleanup_df casts them to float and a stated 0 to NaN (:282), and an empty answer
    # labels its columns otherwise. startdatetime runs from `first` through `last`, UTC dates.
    calendars = yfinance.Calendars(start=first, end=last)
    query = calendars._get_startdatetime_operators(first, last)
    if countries:
        query.append(CalendarQuery("or", [CalendarQuery("eq", ["country_code", c]) for c in countries]))
    kind = PREDEFINED_CALENDARS["economic_event"]
    body = {"sortType": "DESC", "entityIdType": "economic_event", "sortField": kind["sortField"],
            "includeFields": kind["includeFields"], "size": 100, "offset": offset, "query": query.to_dict()}
    answer = calendars._data.post(CALENDAR_URL, params={"lang": "en-US", "region": "US"}, body=body).json()
    finance = answer.get("finance") or {}
    if finance.get("error"):
        raise RuntimeError(f"economic calendar: {finance['error']}")
    document = ((finance.get("result") or [{}])[0].get("documents") or [{}])[0]
    ids = [column.get("id") for column in document.get("columns", [])]
    out = []
    for cells in document.get("rows", []):
        row = dict(zip(ids, cells))
        name, country, stamp = (word(row.get(k)) for k in ("econ_release", "country_code", "startdatetime"))
        if not (name and country and stamp):
            continue
        out.append({"name": row["econ_release"], "country": country,
                    "time": int(datetime.datetime.fromisoformat(stamp).timestamp()),
                    "period": word(row.get("period")), "actual": word(row.get("after_release_actual")),
                    "estimate": word(row.get("consensus_estimate")), "prior": word(row.get("prior_release_actual")),
                    "revised_from": word(row.get("originally_reported_actual"))})
    return out


def screen(name, count):
    # yf.screen(name, count=count) (screener/screener.py:64, :179): the predefined query's quotes in
    # Yahoo's order, change_pct in percent.
    out = []
    for q in yfinance.screen(name, count=count).get("quotes", []):
        symbol = word(q.get("symbol"))
        if symbol:
            out.append({"symbol": symbol, "quote_type": word(q.get("quoteType")),
                        "name": word(q.get("longName")) or word(q.get("shortName")),
                        "last": number(q.get("regularMarketPrice")),
                        "change": number(q.get("regularMarketChange")),
                        "change_pct": number(q.get("regularMarketChangePercent")),
                        "volume": number(q.get("regularMarketVolume")),
                        "market_cap": number(q.get("marketCap")), "exchange": word(q.get("exchange"))})
    return out


def listings(symbols):
    # Ticker.info's identity keys, one dict a symbol; an unknown symbol's are all None.
    out = []
    for symbol in symbols:
        raw = yfinance.Ticker(symbol).info
        first = integer(raw.get("firstTradeDateMilliseconds"))
        tradeable = raw.get("tradeable")
        out.append({"symbol": symbol, "quote_type": word(raw.get("quoteType")),
                    "exchange": word(raw.get("exchange")), "exchange_name": word(raw.get("fullExchangeName")),
                    "currency": word(raw.get("currency")), "market_state": word(raw.get("marketState")),
                    "time_zone": word(raw.get("exchangeTimezoneName")),
                    "front": word(raw.get("underlyingSymbol")),
                    "tradeable": tradeable if isinstance(tradeable, bool) else None,
                    "first_trade_utc": first // 1000 if first is not None else None,
                    "expire_utc": integer(raw.get("expireDate"))})
    return out


def shorts(symbol):
    # Ticker.info's short interest: the month's figure and the one before, each with its settlement day.
    raw = yfinance.Ticker(symbol).info
    day = lambda v: utc_day(integer(v)).isoformat() if integer(v) is not None else None
    return {"shares": number(raw.get("sharesShort")), "day": day(raw.get("dateShortInterest")),
            "prior_shares": number(raw.get("sharesShortPriorMonth")),
            "prior_day": day(raw.get("sharesShortPreviousMonthDate")),
            "days_to_cover": number(raw.get("shortRatio")),
            "percent_of_float": number(raw.get("shortPercentOfFloat"))}


RATINGS = (("strongBuy", "strong_buy"), ("buy", "buy"), ("hold", "hold"), ("sell", "sell"),
           ("strongSell", "strong_sell"))


def change(row):
    # One upgrades_downgrades row, but its index: when it was.
    return {"firm": word(row.get("Firm")), "to_grade": word(row.get("ToGrade")),
            "from_grade": word(row.get("FromGrade")), "action": word(row.get("Action")),
            "target_action": word(row.get("priceTargetAction")),
            "target": cell(row.get("currentPriceTarget")), "prior_target": cell(row.get("priorPriceTarget"))}


def analyst(symbol):
    # Ticker.analyst_price_targets, .recommendations and .upgrades_downgrades (ticker.py): the target
    # dict, a row of rating counts a month back (period "0m" now), and every grade change by
    # GradeDate, newest first; each empty for a symbol no analyst covers.
    ticker = yfinance.Ticker(symbol)
    target = ticker.analyst_price_targets or {}
    ratings, changes = ticker.recommendations, ticker.upgrades_downgrades
    return {"target": {k: number(target.get(k)) for k in ("current", "high", "low", "mean", "median")},
            "ratings": [{"period": word(r.get("period")),
                         **{k: integer(cell(r.get(y))) for y, k in RATINGS}}
                        for _, r in (ratings.iterrows() if ratings is not None else [])],
            "changes": [{"day": stamp.date().isoformat(), **change(r)}
                        for stamp, r in (changes.iterrows() if changes is not None else [])]}


def ratings(symbol):
    # Ticker.upgrades_downgrades (ticker.py), each change at its GradeDate, an instant in UTC with no
    # zone on it; empty for a symbol no analyst covers.
    frame = yfinance.Ticker(symbol).upgrades_downgrades
    return [{"at": int(stamp.timestamp()), **change(r)}
            for stamp, r in (frame.iterrows() if frame is not None else [])]


def consensus(stated, currency):
    raw = lambda k: (stated.get(k) or {}).get("raw")
    return {"low": number(raw("low")), "mean": number(raw("avg")), "high": number(raw("high")),
            "analysts": integer(raw("numberOfAnalysts")), "currency": word(stated.get(currency))}


def estimates(symbol):
    # quoteSummary's earningsTrend as yfinance fetches it (scrapers/analysis.py:239), its first four
    # periods: the frames yfinance builds of them (Ticker.earnings_estimate, .revenue_estimate) drop
    # `endDate`. A symbol no analyst covers has no trend, or one of zeros.
    trend = yfinance.Ticker(symbol)._analysis._fetch_earnings_trend(None).get("trend") or []
    return [{"period": word(e.get("period")), "end": word(e.get("endDate")),
             "eps": consensus(e.get("earningsEstimate") or {}, "earningsCurrency"),
             "revenue": consensus(e.get("revenueEstimate") or {}, "revenueCurrency")} for e in trend[:4]]
