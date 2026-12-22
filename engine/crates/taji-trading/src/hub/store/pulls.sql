-- The pull log, `<root>/pulls.db`: the kernel runs this on every open, and
-- `ui/walk/seed.py` on the log it lays.

CREATE TABLE IF NOT EXISTS pulls(
    id INTEGER PRIMARY KEY,
    at_utc INTEGER NOT NULL,
    done_utc INTEGER,
    status TEXT NOT NULL,
    provider TEXT NOT NULL,
    product TEXT NOT NULL,
    dataset INTEGER NOT NULL,
    ask BLOB NOT NULL,
    request BLOB,
    rows INTEGER,
    cost_usd TEXT NOT NULL,
    format TEXT,
    body BLOB,
    body_len INTEGER
) STRICT;
CREATE INDEX IF NOT EXISTS pulls_at ON pulls(at_utc);
CREATE INDEX IF NOT EXISTS pulls_product ON pulls(provider, product, at_utc);
CREATE INDEX IF NOT EXISTS pulls_dataset ON pulls(dataset, id);
-- Where each pull's ask reaches to: a read takes only the pulls its span needs.
CREATE INDEX IF NOT EXISTS pulls_reach ON pulls(dataset, coalesce(ask ->> 'to', at_utc));
-- Each span a write of a bars series newly answered with rows, a fetch's
-- overlap aside: what a composed read takes as that member's answer.
CREATE TABLE IF NOT EXISTS added(
    dataset INTEGER NOT NULL,
    from_utc INTEGER NOT NULL,
    to_utc INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS added_dataset ON added(dataset);
-- Each span a bars series' provider was asked and dropped from, another
-- member's rows answering first: what a composed read asks it again.
CREATE TABLE IF NOT EXISTS hedged(
    dataset INTEGER NOT NULL,
    from_utc INTEGER NOT NULL,
    to_utc INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS hedged_dataset ON hedged(dataset);
-- A registration's answer, zstd, once however many pulls hold the same bytes:
-- `hash` their SHA-256 in hex, which each such pull's ask names as `body`.
CREATE TABLE IF NOT EXISTS bodies(
    hash TEXT PRIMARY KEY,
    body BLOB NOT NULL,
    body_len INTEGER NOT NULL
) STRICT;
-- The version of its plugin each process source was last seated at.
CREATE TABLE IF NOT EXISTS seated(
    provider TEXT PRIMARY KEY,
    version TEXT NOT NULL
) STRICT;
-- The plugin whose buy a pull is, and the desk of the verb call it bought
-- inside: one row per such pull, none for any other.
CREATE TABLE IF NOT EXISTS buyers(
    pull INTEGER PRIMARY KEY,
    plugin TEXT NOT NULL,
    desk TEXT NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS dumps(
    id INTEGER PRIMARY KEY,
    at_utc INTEGER NOT NULL,
    dataset INTEGER NOT NULL,
    through_pull_id INTEGER NOT NULL
) STRICT;
