import type { DayQuote } from "@taji/plugin";

export function Row(p: { item: string; quote: DayQuote | undefined }) {
  const q = p.quote;
  const move = Number((q?.change ?? "").replace("\u2212", "-"));
  const tone = move < 0 ? "var(--down)" : move > 0 ? "var(--up)" : "inherit";
  return (
    <tr>
      <th>{p.item.replace("equity:", "")}</th>
      <td>{q?.last ?? "…"}</td>
      <td style={{ color: tone }}>{q?.change ?? ""}</td>
      <td style={{ color: tone }}>{q?.change_pct ?? ""}</td>
    </tr>
  );
}
