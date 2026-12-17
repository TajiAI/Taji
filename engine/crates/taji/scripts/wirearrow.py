#!/usr/bin/env python3
"""Decodes the kernel's Arrow answers (`bars`, `chains`, `quotes`, `series` and the reference products `instrument`, `search`, `details`,
`fundamentals`, `news`, `corporate_actions`, `filings`, `screener` under `/get/`) for the walks and gates.

`body(content_type, raw)` is a JSON body as text, or an `Arrow` for `application/vnd.apache.arrow.stream`:
`.rows` one dict per row (`Decimal128` as `decimal.Decimal`, never float; instants `datetime`, an expiry `date`; a reference
row's instants `Int64` seconds, its dates `date`, `news.symbols` and `filings.symbols` lists, `instrument.tick_schedule` a list of `{from, increment}`, `details.sources` of `{column, provider}`),
`.meta` the schema metadata, with `missing`, `expiries`, `spot`, `feed` and `source` parsed from their JSON strings.
"""
import io, json
import pyarrow as pa

ARROW = "application/vnd.apache.arrow.stream"
JSON_META = ("missing", "expiries", "spot", "feed", "source")


class Arrow:
    def __init__(self, raw):
        table = pa.ipc.open_stream(io.BytesIO(raw)).read_all()
        self.names = table.schema.names
        self.rows = table.to_pylist()
        self.meta = {k.decode(): v.decode() for k, v in (table.schema.metadata or {}).items()}
        for k in JSON_META:
            if k in self.meta: self.meta[k] = json.loads(self.meta[k])

    @classmethod
    def empty(cls):
        a = cls.__new__(cls); a.names, a.rows, a.meta = [], [], {}
        return a

    @property
    def source(self):
        """Where the answer came from: the one word every symbol shares, else the sorted words joined by `/`; a
        symbol's source may itself be a list of words."""
        s = self.meta.get("source")
        words = set()
        for w in (s.values() if isinstance(s, dict) else [s] if isinstance(s, str) else s) or []:
            words |= set(w) if isinstance(w, list) else {w}
        return "/".join(sorted(words)) or None

    def column(self, name): return [r[name] for r in self.rows]

    def __len__(self): return len(self.rows)

    def __repr__(self): return f"Arrow({len(self.rows)} rows, meta {json.dumps(self.meta, default=str)[:200]})"


def body(content_type, raw):
    if (content_type or "").split(";")[0].strip() == ARROW: return Arrow(raw)
    return raw.decode()

