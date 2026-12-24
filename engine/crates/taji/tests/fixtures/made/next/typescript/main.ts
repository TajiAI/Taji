import { plugin } from "@taji/process";

const p = plugin();
const ROW = { ts_utc: 1700000000, level: 1 };

p.read("madets.level", async (ask) => {
  await p.get("bars", `symbols=${ask.class}:${ask.asked}&timeframe=1m&from=0`, { rows: true });
  return [ROW];
});

p.stream(async (sub) => {
  p.push(sub.sub, [ROW]);
  p.end(sub.sub, 503, "played");
});

p.run();
