-- The catalog, `<root>/catalog.db`: the kernel runs this on every open, and
-- `ui/walk/seed.py` on the catalog it lays. One table per product, each with
-- its coverage. `id` is `layout::dataset_id` of the dataset's key. An `events`
-- row's `symbol` is its key past the class,
-- `<SYMBOL|->:<session>[?<asked>]`, so two asks of one symbol are two rows.

CREATE TABLE IF NOT EXISTS bars(
    id INTEGER PRIMARY KEY,
    provider TEXT NOT NULL,
    class TEXT NOT NULL,
    symbol TEXT NOT NULL,
    interval TEXT NOT NULL,
    adjustment TEXT NOT NULL,
    rows INTEGER NOT NULL,
    UNIQUE (symbol, interval, adjustment, provider, class)
) STRICT;

-- `session` the session whose minutes the span holds (an extended span holds
-- the regular). A span with no rows is a vendor's empty answer.
CREATE TABLE IF NOT EXISTS bar_spans(
    dataset INTEGER NOT NULL REFERENCES bars ON DELETE CASCADE,
    from_utc INTEGER NOT NULL,
    to_utc INTEGER NOT NULL,
    session TEXT
) STRICT;
CREATE INDEX IF NOT EXISTS bar_spans_dataset ON bar_spans(dataset, from_utc);

CREATE TABLE IF NOT EXISTS chains(
    id INTEGER PRIMARY KEY,
    provider TEXT NOT NULL,
    class TEXT,
    symbol TEXT NOT NULL,
    rows INTEGER NOT NULL,
    UNIQUE (symbol, provider, class)
) STRICT;

-- A New York session date, `YYYY-MM-DD`; with no rows, the day listed nothing.
CREATE TABLE IF NOT EXISTS chain_days(
    dataset INTEGER NOT NULL REFERENCES chains ON DELETE CASCADE,
    day TEXT NOT NULL,
    PRIMARY KEY (dataset, day)
) STRICT;

CREATE TABLE IF NOT EXISTS events(
    id INTEGER PRIMARY KEY,
    product TEXT NOT NULL,
    provider TEXT NOT NULL,
    class TEXT NOT NULL,
    symbol TEXT NOT NULL,
    axis TEXT NOT NULL,
    rows INTEGER NOT NULL,
    UNIQUE (symbol, product, provider, class)
) STRICT;

CREATE TABLE IF NOT EXISTS event_spans(
    dataset INTEGER NOT NULL REFERENCES events ON DELETE CASCADE,
    from_utc INTEGER NOT NULL,
    to_utc INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS event_spans_dataset ON event_spans(dataset);

-- `name` the dataset's key, `series:<name>@<n>`; `registration` (JSONB) what
-- `data/register` declared; `columns` (JSONB) a table's, null for a `file`,
-- which keeps a row here for its declaration and one in `files`.
CREATE TABLE IF NOT EXISTS series(
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    registration BLOB NOT NULL,
    columns BLOB,
    rows INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS files(
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE
) STRICT;

-- Every pull the store has taken in: `error` why its rows are not held.
CREATE TABLE IF NOT EXISTS applied(
    pull_id INTEGER PRIMARY KEY,
    dataset INTEGER NOT NULL,
    error TEXT
) STRICT;

CREATE VIEW IF NOT EXISTS datasets AS
    SELECT id, 'bars' AS product, provider, symbol FROM bars
    UNION ALL SELECT id, 'chains', provider, symbol FROM chains
    UNION ALL SELECT id, product, provider, symbol FROM events
    UNION ALL SELECT id, 'series', 'agent', name FROM series
    UNION ALL SELECT id, 'files', 'agent', name FROM files;
