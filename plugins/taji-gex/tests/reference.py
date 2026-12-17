#!/usr/bin/env python3
"""Independent Black-Scholes / Black-76 GEX reference and fixture generator."""

from datetime import date, datetime, timezone
import json
import math
from pathlib import Path
from zoneinfo import ZoneInfo

NY = ZoneInfo("America/New_York")
SECONDS_PER_YEAR = 365.0 * 86400.0
SQRT_2 = math.sqrt(2.0)
SQRT_2PI = math.sqrt(2.0 * math.pi)


def norm_cdf(x: float) -> float:
    return 0.5 * (1.0 + math.erf(x / SQRT_2))


def norm_pdf(x: float) -> float:
    return math.exp(-0.5 * x * x) / SQRT_2PI


def bs_delta(s: float, k: float, t: float, iv: float, r: float, right: str, black76: bool) -> float:
    vol = iv * math.sqrt(t)
    drift = 0.0 if black76 else r
    d1 = (math.log(s / k) + (drift + 0.5 * iv * iv) * t) / vol
    disc = math.exp(-r * t) if black76 else 1.0
    if right == "call":
        return disc * norm_cdf(d1)
    return disc * (norm_cdf(d1) - 1.0)


def bs_price(s: float, k: float, t: float, iv: float, r: float, right: str, black76: bool) -> float:
    vol = iv * math.sqrt(t)
    drift = 0.0 if black76 else r
    d1 = (math.log(s / k) + (drift + 0.5 * iv * iv) * t) / vol
    d2 = d1 - vol
    disc = math.exp(-r * t)
    if black76:
        if right == "call":
            return disc * (s * norm_cdf(d1) - k * norm_cdf(d2))
        return disc * (k * norm_cdf(-d2) - s * norm_cdf(-d1))
    if right == "call":
        return s * norm_cdf(d1) - k * disc * norm_cdf(d2)
    return k * disc * norm_cdf(-d2) - s * norm_cdf(-d1)


def greeks(s: float, k: float, t: float, iv: float, r: float, right: str, black76: bool) -> dict:
    sqrt_t = math.sqrt(t)
    vol = iv * sqrt_t
    drift = 0.0 if black76 else r
    d1 = (math.log(s / k) + (drift + 0.5 * iv * iv) * t) / vol
    d2 = d1 - vol
    pdf = norm_pdf(d1)
    disc = math.exp(-r * t) if black76 else 1.0

    delta = disc * (norm_cdf(d1) if right == "call" else norm_cdf(d1) - 1.0)
    gamma = disc * pdf / (s * vol)
    vega = disc * s * pdf * sqrt_t
    vanna = -disc * pdf * d2 / iv
    if black76:
        charm = r * delta + disc * pdf * d2 / (2.0 * t)
    else:
        charm = -pdf * (2.0 * r * t - d2 * vol) / (2.0 * t * vol)

    return {
        "delta": delta,
        "gamma": gamma,
        "vanna": vanna,
        "charm": charm,
        "vega": vega,
    }


def check_finite_differences() -> None:
    s, k, t, iv, r = 6000.0, 5950.0, 18.25 / 365.0, 0.21, 0.04
    ds, div, dt = 1e-3, 1e-6, 1e-7
    for black76 in (False, True):
        for right in ("call", "put"):
            g = greeks(s, k, t, iv, r, right, black76)
            fd_delta = (bs_price(s + ds, k, t, iv, r, right, black76)
                        - bs_price(s - ds, k, t, iv, r, right, black76)) / (2.0 * ds)
            fd_gamma = (bs_delta(s + ds, k, t, iv, r, right, black76)
                        - bs_delta(s - ds, k, t, iv, r, right, black76)) / (2.0 * ds)
            fd_vanna = (bs_delta(s, k, t, iv + div, r, right, black76)
                        - bs_delta(s, k, t, iv - div, r, right, black76)) / (2.0 * div)
            fd_charm = -(bs_delta(s, k, t + dt, iv, r, right, black76)
                         - bs_delta(s, k, t - dt, iv, r, right, black76)) / (2.0 * dt)
            fd_vega = (bs_price(s, k, t, iv + div, r, right, black76)
                       - bs_price(s, k, t, iv - div, r, right, black76)) / (2.0 * div)
            for name, analytic, numeric in (
                ("delta", g["delta"], fd_delta),
                ("gamma", g["gamma"], fd_gamma),
                ("vanna", g["vanna"], fd_vanna),
                ("charm", g["charm"], fd_charm),
                ("vega", g["vega"], fd_vega),
            ):
                tol = 1e-6 * max(1.0, abs(numeric))
                assert abs(analytic - numeric) <= tol, (
                    f"{name} mismatch (black76={black76}, {right}): {analytic} vs {numeric}"
                )


def expires_at(expiry_iso: str, am_settled: bool = False) -> int:
    d = date.fromisoformat(expiry_iso)
    h, m = (9, 30) if am_settled else (16, 0)
    return int(datetime(d.year, d.month, d.day, h, m, tzinfo=NY).timestamp())


def contract_exposure(c: dict, spot: float, t_years: float, lens: str, units: str, rate: float, black76: bool) -> float:
    sign = 1.0 if (lens == "delta" or c["right"] == "call") else -1.0
    oi = c["oi"]
    m = c["multiplier"]
    if lens in ("gamma", "delta", "vanna", "charm", "vega"):
        g = greeks(spot, c["strike"], t_years, c["iv"], rate, c["right"], black76)
    if lens == "gamma":
        val = g["gamma"] * oi * m * spot * spot * 0.01
        if units == "underlying":
            val /= spot
    elif lens == "delta":
        val = g["delta"] * oi * m * spot
        if units == "underlying":
            val /= spot
    elif lens == "vanna":
        val = g["vanna"] * oi * m * spot
        if units == "underlying":
            val /= spot
    elif lens == "charm":
        val = (g["charm"] / 365.0) * oi * m * spot
        if units == "underlying":
            val /= spot
    elif lens == "vega":
        val = g["vega"] * 0.01 * oi * m
    elif lens == "iv_oi":
        val = c["iv"] * oi
    elif lens == "oi":
        val = oi
    else:
        raise ValueError(lens)
    return sign * val


def better_tie(strike: float, best_strike: float, spot: float) -> bool:
    da, db = abs(strike - spot), abs(best_strike - spot)
    return da < db or (da == db and strike < best_strike)


def snapshot(contracts: list[dict], spot: float, now_utc: int, lens: str, units: str, rate: float, window_pct: float, black76: bool = False) -> dict:
    today = datetime.fromtimestamp(now_utc, tz=timezone.utc).astimezone(NY).date()
    selected = []
    for c in contracts:
        if c["iv"] > 0.0 and c["oi"] > 0.0 and c["expires_utc"] > now_utc:
            t_years = (c["expires_utc"] - now_utc) / SECONDS_PER_YEAR
            selected.append((c, t_years))

    def net_at(p: float) -> float:
        return sum(contract_exposure(c, p, t, lens, units, rate, black76) for c, t in selected)

    calls_total = 0.0
    puts_total = 0.0
    same_day = 0.0
    above_spot = 0.0
    below_spot = 0.0
    by_strike: dict[float, dict] = {}
    by_expiry: dict[int, dict] = {}

    for c, t in selected:
        exp = contract_exposure(c, spot, t, lens, units, rate, black76)
        if c["right"] == "call":
            calls_total += exp
        else:
            puts_total += exp
        exp_date = date.fromisoformat(c["expiry"])
        if exp_date == today:
            same_day += exp
        if c["strike"] >= spot:
            above_spot += exp
        else:
            below_spot += exp

        row = by_strike.setdefault(c["strike"], {
            "price": c["strike"],
            "value": 0.0,
            "calls": 0.0,
            "puts": 0.0,
            "d0": 0.0,
            "d1_7": 0.0,
            "d8_30": 0.0,
            "d31_60": 0.0,
            "d61_120": 0.0,
            "d121": 0.0,
        })
        row["value"] += exp
        if c["right"] == "call":
            row["calls"] += exp
        else:
            row["puts"] += exp
        days = (exp_date - today).days
        if days <= 0:
            row["d0"] += exp
        elif days <= 7:
            row["d1_7"] += exp
        elif days <= 30:
            row["d8_30"] += exp
        elif days <= 60:
            row["d31_60"] += exp
        elif days <= 120:
            row["d61_120"] += exp
        else:
            row["d121"] += exp

        erow = by_expiry.setdefault(c["expires_utc"], {
            "expiry_utc": c["expires_utc"],
            "net": 0.0,
            "calls": 0.0,
            "puts": 0.0,
        })
        erow["net"] += exp
        if c["right"] == "call":
            erow["calls"] += exp
        else:
            erow["puts"] += exp

    net = calls_total + puts_total

    call_wall = None
    put_wall = None
    magnet = None
    for k in sorted(by_strike):
        v = by_strike[k]["value"]
        if k >= spot and v > 0.0:
            if call_wall is None or v > call_wall[1] or (v == call_wall[1] and better_tie(k, call_wall[0], spot)):
                call_wall = (k, v)
        if k <= spot and v < 0.0:
            if put_wall is None or v < put_wall[1] or (v == put_wall[1] and better_tie(k, put_wall[0], spot)):
                put_wall = (k, v)
        av = abs(v)
        if magnet is None or av > magnet[1] or (av == magnet[1] and better_tie(k, magnet[0], spot)):
            magnet = (k, av)

    # Flip
    def bisect(lo: float, f_lo: float, hi: float) -> float:
        for _ in range(60):
            if hi - lo < 0.01:
                break
            mid = 0.5 * (lo + hi)
            fm = net_at(mid)
            if fm == 0.0:
                return mid
            if (f_lo < 0.0) == (fm < 0.0):
                lo, f_lo = mid, fm
            else:
                hi = mid
        return 0.5 * (lo + hi)

    if net == 0.0:
        flip = spot
    else:
        roots = []
        for direction in (-1, 1):
            prev_p, prev_v = spot, net
            for step in range(1, 201):
                curr_p = spot * (1.0 + direction * step * 0.0025)
                curr_v = net_at(curr_p)
                if curr_v == 0.0:
                    roots.append(curr_p)
                    break
                if (prev_v < 0.0) != (curr_v < 0.0):
                    if prev_p < curr_p:
                        roots.append(bisect(prev_p, prev_v, curr_p))
                    else:
                        roots.append(bisect(curr_p, curr_v, prev_p))
                    break
                prev_p, prev_v = curr_p, curr_v
        if not roots:
            flip = None
        elif len(roots) == 1:
            flip = roots[0]
        else:
            flip = roots[0] if better_tie(roots[0], roots[1], spot) else roots[1]

    # Max pain (front expiry only)
    front_utc = min(c["expires_utc"] for c, _ in selected)
    front = [c for c, _ in selected if c["expires_utc"] == front_utc]
    front_strikes = sorted({c["strike"] for c in front})
    best_mp = None
    for k in front_strikes:
        payout = sum(
            c["oi"] * c["multiplier"] * (max(0.0, k - c["strike"]) if c["right"] == "call" else max(0.0, c["strike"] - k))
            for c in front
        )
        if best_mp is None or payout < best_mp[1] or (payout == best_mp[1] and better_tie(k, best_mp[0], spot)):
            best_mp = (k, payout)

    lo_s = spot * (1.0 - window_pct / 100.0)
    hi_s = spot * (1.0 + window_pct / 100.0)
    strikes = [by_strike[k] for k in sorted(by_strike) if lo_s <= k <= hi_s]
    if len(strikes) > 1024:
        strikes.sort(key=lambda r: (abs(r["price"] - spot), r["price"]))
        strikes = sorted(strikes[:1024], key=lambda r: r["price"])

    k_max = int(math.floor(window_pct / 0.25))
    curve = []
    for step in range(-k_max, k_max + 1):
        p = spot * (1.0 + step * 0.0025)
        if p > 0.0:
            curve.append([p, net_at(p)])

    expiries = [by_expiry[k] for k in sorted(by_expiry)]

    return {
        "levels": {
            "net": net,
            "calls": calls_total,
            "puts": puts_total,
            "same_day": same_day,
            "above_spot": above_spot,
            "below_spot": below_spot,
            "flip": flip,
            "call_wall": call_wall[0] if call_wall else None,
            "put_wall": put_wall[0] if put_wall else None,
            "magnet": magnet[0] if magnet else None,
            "max_pain": best_mp[0] if best_mp else None,
        },
        "strikes": strikes,
        "curve": curve,
        "expiries": expiries,
    }


def main() -> None:
    check_finite_differences()

    now_utc = int(datetime(2026, 11, 30, 15, 0, 0, tzinfo=timezone.utc).timestamp())
    spot = 6000.0
    rate = 0.04
    window_pct = 15.0

    exp_0dte = "2026-11-30"
    exp_dec = "2026-12-18"
    utc_0dte = expires_at(exp_0dte)
    utc_dec = expires_at(exp_dec)

    contracts = [
        {"strike": 5900.0, "right": "put",  "expiry": exp_0dte, "expires_utc": utc_0dte, "iv": 0.22,  "oi": 1400.0, "multiplier": 100.0},
        {"strike": 6050.0, "right": "call", "expiry": exp_0dte, "expires_utc": utc_0dte, "iv": 0.17,  "oi": 1600.0, "multiplier": 100.0},
        {"strike": 5950.0, "right": "call", "expiry": exp_dec,  "expires_utc": utc_dec,  "iv": 0.20,  "oi": 900.0,  "multiplier": 100.0},
        {"strike": 6050.0, "right": "put",  "expiry": exp_dec,  "expires_utc": utc_dec,  "iv": 0.185, "oi": 700.0,  "multiplier": 100.0},
        {"strike": 6150.0, "right": "put",  "expiry": exp_dec,  "expires_utc": utc_dec,  "iv": 0.19,  "oi": 1100.0, "multiplier": 100.0},
        {"strike": 6200.0, "right": "call", "expiry": exp_dec,  "expires_utc": utc_dec,  "iv": 0.0,   "oi": 2000.0, "multiplier": 100.0},
    ]

    lenses = ("gamma", "delta", "vanna", "charm", "vega", "iv_oi", "oi")
    units_list = ("usd", "underlying")

    cases = {}
    for lens in lenses:
        for units in units_list:
            key = f"{lens}:{units}"
            cases[key] = snapshot(contracts, spot, now_utc, lens, units, rate, window_pct)

    fixture = {
        "now_utc": now_utc,
        "spot": spot,
        "rate": rate,
        "window_pct": window_pct,
        "contracts": contracts,
        "cases": cases,
    }

    out = Path(__file__).with_name("fixture.json")
    out.write_text(json.dumps(fixture, indent=2) + "\n", encoding="utf-8")

    for lens in lenses:
        usd_net = cases[f"{lens}:usd"]["levels"]["net"]
        und_net = cases[f"{lens}:underlying"]["levels"]["net"]
        flip = cases[f"{lens}:usd"]["levels"]["flip"]
        print(f"{lens:6s}  usd={usd_net:18.6f}  underlying={und_net:16.6f}  flip={flip}")


if __name__ == "__main__":
    main()
