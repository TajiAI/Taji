// The zones the display zone is picked from (the bottom bar's clock, the time axis's menu, chart Settings), in
// order, and the offset the clock wears for each.

type Zone = { id: string; name: string };

export const ZONES: readonly Zone[] = [
  { id: "America/New_York", name: "New York" },
  { id: "America/Chicago", name: "Chicago" },
  { id: "Europe/London", name: "London" },
  { id: "Europe/Berlin", name: "Berlin" },
  { id: "Asia/Tokyo", name: "Tokyo" },
  { id: "Asia/Hong_Kong", name: "Hong Kong" },
  { id: "Australia/Sydney", name: "Sydney" },
  { id: "UTC", name: "UTC" },
];

/** The offset word at `at`: `UTC-4`, `UTC+5:30`, `UTC` at zero. */
export function offsetOf(zone: string, at = new Date()): string {
  const offset = new Intl.DateTimeFormat("en-US", { timeZone: zone, timeZoneName: "shortOffset" }).formatToParts(at).find((part) => part.type === "timeZoneName")?.value ?? "GMT";
  // ICU spells zero `GMT` or `GMT+0` by engine.
  return offset.replace(/^GMT(\+0)?$/, "GMT").replace("GMT", "UTC");
}

/** Minutes east of UTC at `at`. */
function minutesOf(zone: string, at: Date): number {
  const [, sign, h = "0", m = "0"] = offsetOf(zone, at).match(/^UTC(?:([+-])(\d+)(?::(\d+))?)?$/) ?? [];
  return (sign === "-" ? -1 : 1) * (Number(h) * 60 + Number(m));
}

/** The common zones and this device's own when it is not one of them, named by its city,
 *  in order: UTC, then west to east, a tie by name. */
export function zonesFor(device: string, at = new Date()): Zone[] {
  const all = ZONES.some((z) => z.id === device) ? [...ZONES] : [...ZONES, { id: device, name: device.split("/").at(-1)!.replaceAll("_", " ") }];
  const rank = (z: Zone) => (z.id === "UTC" ? -Infinity : minutesOf(z.id, at));
  return all.sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name));
}

/** `t` (UTC seconds) on `zone`'s wall: its date and HH:MM. */
export function wallOf(t: number, zone: string): { date: string; time: string } {
  const at = new Date(t * 1000 + minutesOf(zone, new Date(t * 1000)) * 60_000).toISOString();
  return { date: at.slice(0, 10), time: at.slice(11, 16) };
}

/** The UTC seconds of a wall-clock time in `zone`; a day or month past its range rolls over the calendar. A time the clocks skip
 *  lands after the gap, a repeated one is its first instance. */
export function wallToUtc(zone: string, year: number, month: number, day: number, hour: number, minute: number): number {
  const wall = Date.UTC(year, month - 1, day, hour, minute);
  // The offsets a day either side of the wall are the two the day's one change can switch between.
  const before = minutesOf(zone, new Date(wall - 86_400_000));
  const after = minutesOf(zone, new Date(wall + 86_400_000));
  for (const offset of [before, after]) {
    const at = wall - offset * 60_000;
    if (minutesOf(zone, new Date(at)) === offset) return at / 1000;
  }
  return (wall - before * 60_000) / 1000;
}

/** The UTC seconds `date` at `time` (HH:MM) names on `zone`'s wall; NaN for a malformed date or time. */
export function instantOn(date: string, time: string, zone: string): number {
  const d = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  const t = /^(\d{2}):(\d{2})$/.exec(time);
  return d && t ? wallToUtc(zone, +d[1]!, +d[2]!, +d[3]!, +t[1]!, +t[2]!) : NaN;
}
