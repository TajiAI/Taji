import { plugin } from "@taji/process";

const p = plugin();
const row = (words: Record<string, string> = {}) => ({ ts_utc: 1700000000, level: Number(words.scale ?? 1) });

p.read("madets.level", async (ask) => {
  await p.get("bars", `symbols=${ask.class}:${ask.asked}&timeframe=1m&from=0`, { rows: true });
  return [row(ask.words)];
});

p.stream(async (sub) => {
  p.push(sub.sub, [row(sub.words)]);
  p.end(sub.sub, 503, "played");
});

p.run();
