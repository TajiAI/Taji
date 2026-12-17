import calendar
import csv
import datetime
import os

import taji

p = taji.plugin()


@p.read("bars")
def bars(ask):
    path = os.path.join(os.environ["HOME"], ask["asked"] + ".csv")
    if not os.path.exists(path):
        raise taji.Refused(404, "not_listed", f"no {ask['asked']}.csv")
    lo, hi = ask["from"], ask["to"]
    rows = []
    with open(path, newline="") as f:
        for r in csv.DictReader(f):
            ts = calendar.timegm(datetime.date.fromisoformat(r["date"]).timetuple())
            if (lo is None or ts >= lo) and (hi is None or ts < hi):
                rows.append({"ts_utc": ts, **{k: r[k] for k in ("open", "high", "low", "close", "volume")}})
    return rows


p.run()
