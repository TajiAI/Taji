import type { DayQuote } from "@taji/plugin";

export function Row(p: { item: string; quote: DayQuote | undefined }) {
  const q = p.quote;
  const tone = q?.change?.startsWith("-") ? "var(--down)" : "var(--up)";
  return (
    <tr>
      <th>{p.item.replace("equity:", "")}</th>
      <td>{q?.last ?? "…"}</td>
      <td style={{ color: tone }}>{q?.change ?? ""}</td>
      <td style={{ color: tone }}>{q?.change_pct ?? ""}</td>
    </tr>
  );
}
