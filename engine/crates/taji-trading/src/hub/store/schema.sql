-- The store's rows, `<root>/taji.duckdb`: the kernel runs this on every open, and
-- the script that writes a store file (`seed.py`) runs
-- it too. A change bumps `SCHEMA` in `store/db.rs`. A decimal is a price's,
-- an IV's or a greek's `DECIMAL(18,9)`, a whole count's `DECIMAL(18,6)`
-- (DuckDB's `i64` decimals), or a volume's `DECIMAL(38,10)`, which fits
-- neither (`store/bars.rs`).

CREATE TABLE IF NOT EXISTS meta(schema BIGINT NOT NULL);

-- Every `dataset` is the catalog's id, `layout::dataset_id` of the dataset's key.
-- A series' rows, one table per stored tier (`layout::bars_table`): `t` UTC seconds.
CREATE TABLE IF NOT EXISTS bars_1s(
    dataset BIGINT NOT NULL,
    t BIGINT NOT NULL,
    open DECIMAL(18,9) NOT NULL,
    high DECIMAL(18,9) NOT NULL,
    low DECIMAL(18,9) NOT NULL,
    close DECIMAL(18,9) NOT NULL,
    volume DECIMAL(38,10) NOT NULL,
    vwap DECIMAL(18,9),
    trade_count DECIMAL(18,6),
    up_volume DECIMAL(38,10),
    down_volume DECIMAL(38,10)
);

CREATE TABLE IF NOT EXISTS bars_1m(
    dataset BIGINT NOT NULL,
    t BIGINT NOT NULL,
    open DECIMAL(18,9) NOT NULL,
    high DECIMAL(18,9) NOT NULL,
    low DECIMAL(18,9) NOT NULL,
    close DECIMAL(18,9) NOT NULL,
    volume DECIMAL(38,10) NOT NULL,
    vwap DECIMAL(18,9),
    trade_count DECIMAL(18,6),
    up_volume DECIMAL(38,10),
    down_volume DECIMAL(38,10)
);

CREATE TABLE IF NOT EXISTS bars_5m(
    dataset BIGINT NOT NULL,
    t BIGINT NOT NULL,
    open DECIMAL(18,9) NOT NULL,
    high DECIMAL(18,9) NOT NULL,
    low DECIMAL(18,9) NOT NULL,
    close DECIMAL(18,9) NOT NULL,
    volume DECIMAL(38,10) NOT NULL,
    vwap DECIMAL(18,9),
    trade_count DECIMAL(18,6),
    up_volume DECIMAL(38,10),
    down_volume DECIMAL(38,10)
);

CREATE TABLE IF NOT EXISTS bars_30m(
    dataset BIGINT NOT NULL,
    t BIGINT NOT NULL,
    open DECIMAL(18,9) NOT NULL,
    high DECIMAL(18,9) NOT NULL,
    low DECIMAL(18,9) NOT NULL,
    close DECIMAL(18,9) NOT NULL,
    volume DECIMAL(38,10) NOT NULL,
    vwap DECIMAL(18,9),
    trade_count DECIMAL(18,6),
    up_volume DECIMAL(38,10),
    down_volume DECIMAL(38,10)
);

CREATE TABLE IF NOT EXISTS bars_1h(
    dataset BIGINT NOT NULL,
    t BIGINT NOT NULL,
    open DECIMAL(18,9) NOT NULL,
    high DECIMAL(18,9) NOT NULL,
    low DECIMAL(18,9) NOT NULL,
    close DECIMAL(18,9) NOT NULL,
    volume DECIMAL(38,10) NOT NULL,
    vwap DECIMAL(18,9),
    trade_count DECIMAL(18,6),
    up_volume DECIMAL(38,10),
    down_volume DECIMAL(38,10)
);

CREATE TABLE IF NOT EXISTS bars_4h(
    dataset BIGINT NOT NULL,
    t BIGINT NOT NULL,
    open DECIMAL(18,9) NOT NULL,
    high DECIMAL(18,9) NOT NULL,
    low DECIMAL(18,9) NOT NULL,
    close DECIMAL(18,9) NOT NULL,
    volume DECIMAL(38,10) NOT NULL,
    vwap DECIMAL(18,9),
    trade_count DECIMAL(18,6),
    up_volume DECIMAL(38,10),
    down_volume DECIMAL(38,10)
);

CREATE TABLE IF NOT EXISTS bars_d(
    dataset BIGINT NOT NULL,
    t BIGINT NOT NULL,
    open DECIMAL(18,9) NOT NULL,
    high DECIMAL(18,9) NOT NULL,
    low DECIMAL(18,9) NOT NULL,
    close DECIMAL(18,9) NOT NULL,
    volume DECIMAL(38,10) NOT NULL,
    vwap DECIMAL(18,9),
    trade_count DECIMAL(18,6),
    up_volume DECIMAL(38,10),
    down_volume DECIMAL(38,10)
);

-- A held chain's snapshots: `day` the New York session date, `ts_us` and
-- `knowable_us` the snapshot's instant, then `taji_brokerage::read::chain_fields()`
-- in order (`ts` and `last_ts` µs UTC).
CREATE TABLE IF NOT EXISTS chains(
    dataset BIGINT NOT NULL,
    day DATE NOT NULL,
    seq BIGINT NOT NULL,
    ts_us BIGINT NOT NULL,
    knowable_us BIGINT NOT NULL,
    contract VARCHAR NOT NULL,
    root VARCHAR NOT NULL,
    expiry DATE NOT NULL,
    strike DECIMAL(18,9) NOT NULL,
    "right" VARCHAR NOT NULL,
    listed BOOLEAN NOT NULL,
    tradable BOOLEAN,
    ts BIGINT,
    last_ts BIGINT,
    ticks STRUCT("from" DECIMAL(38,10), increment DECIMAL(38,10))[],
    spread_ticks STRUCT("from" DECIMAL(38,10), increment DECIMAL(38,10))[],
    last_trade_at BIGINT,
    first_notice DATE,
    settlement VARCHAR,
    style VARCHAR,
    expiry_type VARCHAR,
    qty_step DECIMAL(18,9),
    min_qty DECIMAL(18,9),
    multiplier DECIMAL(18,9),
    bid DECIMAL(18,9),
    ask DECIMAL(18,9),
    mid DECIMAL(18,9),
    last DECIMAL(18,9),
    spot DECIMAL(18,9),
    volume DECIMAL(18,6),
    open_interest DECIMAL(18,6),
    bid_size DECIMAL(18,6),
    ask_size DECIMAL(18,6),
    last_size DECIMAL(18,6),
    iv DECIMAL(18,9),
    bid_iv DECIMAL(18,9),
    ask_iv DECIMAL(18,9),
    delta DECIMAL(18,9),
    gamma DECIMAL(18,9),
    theta DECIMAL(18,9),
    vega DECIMAL(18,9),
    rho DECIMAL(18,9),
    theo DECIMAL(18,9),
    std_dev DECIMAL(18,9),
    breakeven DECIMAL(18,9),
    p_itm DECIMAL(18,9),
    p_otm DECIMAL(18,9),
    p_be DECIMAL(18,9),
    p_itm_iv DECIMAL(18,9),
    p_otm_iv DECIMAL(18,9),
    p_be_iv DECIMAL(18,9),
    p_be_short_iv DECIMAL(18,9),
    computed VARCHAR[] NOT NULL
);

-- A held chain snapshot's feed (`Chain::feed`, Yahoo's `delayed`), one row per
-- snapshot its provider named one for: a snapshot with no row names none.
CREATE TABLE IF NOT EXISTS chain_feeds(
    dataset BIGINT NOT NULL,
    day DATE NOT NULL,
    ts_us BIGINT NOT NULL,
    feed VARCHAR NOT NULL
);

-- A registered table's rows: `ts` UTC seconds, `vals` in the catalog's `columns` order.
CREATE TABLE IF NOT EXISTS series(
    dataset BIGINT NOT NULL,
    seq BIGINT NOT NULL,
    ts BIGINT NOT NULL,
    vals DOUBLE[] NOT NULL
);

-- A registered file, verbatim.
CREATE TABLE IF NOT EXISTS files(
    dataset BIGINT PRIMARY KEY,
    name VARCHAR NOT NULL,
    bytes BLOB NOT NULL
);

-- A range product's rows: the vendor row's JSON text at `ts_utc`.
CREATE TABLE IF NOT EXISTS products(
    dataset BIGINT NOT NULL,
    seq BIGINT NOT NULL,
    ts_utc BIGINT NOT NULL,
    "row" VARCHAR NOT NULL
);

-- What search lists before any vendor (`hub/listings.rs`): `class` the wire
-- word, `kind` `etf` or null, `market_cap` FinanceDatabase's tier word, a
-- futures root's `months` (its contract months' codes), `tick` and
-- `point_value`; `built_utc` when `build` wrote the rows; the profile from
-- `summary` on as FinanceDatabase states it, `figi` its composite FIGI.
CREATE TABLE IF NOT EXISTS listings(
    symbol VARCHAR NOT NULL,
    name VARCHAR,
    class VARCHAR NOT NULL,
    kind VARCHAR,
    exchange VARCHAR,
    market_cap VARCHAR,
    delisted BOOLEAN NOT NULL,
    underlying VARCHAR,
    months VARCHAR,
    tick VARCHAR,
    point_value VARCHAR,
    built_utc BIGINT NOT NULL,
    summary VARCHAR,
    currency VARCHAR,
    sector VARCHAR,
    industry VARCHAR,
    country VARCHAR,
    state VARCHAR,
    city VARCHAR,
    website VARCHAR,
    isin VARCHAR,
    cusip VARCHAR,
    figi VARCHAR
);

-- A vendor's listed roster (`hub/assets.rs`), a row per symbol: `symbol`
-- upper-cased, `seq` the vendor's order, `row` the asset as the roster's
-- pull keeps it; `fetched_utc` when that read landed.
CREATE TABLE IF NOT EXISTS assets(
    provider VARCHAR NOT NULL,
    symbol VARCHAR NOT NULL,
    seq BIGINT NOT NULL,
    name VARCHAR,
    exchange VARCHAR,
    tradable BOOLEAN NOT NULL,
    fetched_utc BIGINT NOT NULL,
    "row" VARCHAR NOT NULL,
    PRIMARY KEY (provider, symbol)
);

-- The dated contracts a vendor last listed (`hub/contracts.rs`), no prices:
-- a chain's options under `underlying`, a `contracts=<root>` listing's
-- futures under the root; `listed` the listing's row as the vendor answered
-- it (null off a chain); `fetched_utc` when the answer landed.
CREATE TABLE IF NOT EXISTS contracts(
    provider VARCHAR NOT NULL,
    underlying VARCHAR NOT NULL,
    contract VARCHAR NOT NULL,
    class VARCHAR NOT NULL,
    expiry DATE,
    strike DECIMAL(18,9),
    "right" VARCHAR,
    multiplier DECIMAL(18,9),
    fetched_utc BIGINT NOT NULL,
    listed VARCHAR,
    PRIMARY KEY (provider, contract)
);

-- Every filer's 13F lines off SEC's Form 13F data sets and the 13F-HRs filed
-- after the newest set's window (`store/holdings.rs`), a row per (accession,
-- cusip, put_call), `value` in dollars; a set's lines and its
-- `holdings_13f_sets` row land in one transaction. `accepted_utc` is a
-- filing's acceptance, which a set does not state.
CREATE TABLE IF NOT EXISTS holdings_13f(
    accession VARCHAR NOT NULL,
    filer_cik BIGINT NOT NULL,
    filer_name VARCHAR,
    form VARCHAR NOT NULL,
    amendment VARCHAR,
    quarter DATE NOT NULL,
    filed DATE NOT NULL,
    cusip VARCHAR NOT NULL,
    issuer VARCHAR,
    class_title VARCHAR,
    put_call VARCHAR,
    principal BOOLEAN NOT NULL,
    shares HUGEINT NOT NULL,
    value HUGEINT NOT NULL,
    value_unit_ambiguous BOOLEAN NOT NULL,
    accepted_utc BIGINT
);

CREATE TABLE IF NOT EXISTS holdings_13f_sets(
    name VARCHAR PRIMARY KEY,
    window_end DATE NOT NULL,
    loaded_utc BIGINT NOT NULL
);
