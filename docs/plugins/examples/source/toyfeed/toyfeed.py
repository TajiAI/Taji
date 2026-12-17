import taji

p = taji.plugin()
ROWS = [{"ts_utc": 1704153600, "price": "20.25", "size": 100.0}]


@p.read("toyfeed.levels")
def read(ask):
    if ask["asked"] != "$TOY":
        raise taji.Refused(404, "not_listed", f"no {ask['asked']}")
    lo, hi = ask["from"], ask["to"]
    rows = [r for r in ROWS if (lo is None or r["ts_utc"] >= lo) and (hi is None or r["ts_utc"] < hi)]
    return rows[: ask["limit"]] if ask["limit"] is not None else rows


p.run()
