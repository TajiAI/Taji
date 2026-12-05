// A drawing's tag over the plot: a readout's rows, a pattern's letter or chip, or a
// text drawing's label (a note's box, a comment's
// bubble, a table, an emoji, a sticker, an icon). A label is the drawing's own
// face, so it picks the drawing (`button.text-note`); a readout lets clicks through.
import type { CSSProperties } from "react";
import { ICONS, STICKERS } from "./iconset";
import type { Tag } from "./drawings";
import "./drawtools.css";

/** A note's or callout's font and border width, which its wrapped box's ghost takes too. */
const fontOf = (text: NonNullable<Tag["text"]>): CSSProperties => ({
  fontSize: text.size,
  fontWeight: text.bold ? "bold" : undefined,
  fontStyle: text.italic ? "italic" : undefined,
  ["--tx-bw" as string]: `${text.border ? text.border_width : 0}px`,
});

/** A note's or callout's Text tab rows on its label. */
function typed(text: NonNullable<Tag["text"]>): CSSProperties {
  return {
    ...fontOf(text),
    color: text.color,
    background: text.background ?? "transparent",
    ["--tx-ring" as string]: text.border ? `inset 0 0 0 ${text.border_width}px ${text.border}` : "inset 0 0 0 0 transparent",
  };
}

export default function DrawTag({ tag, id, color, opacity, selected, left, top }: { tag: Tag; id: string; color: string; opacity: number; selected: boolean; left: number; top: number }) {
  const hue = tag.color ?? color;
  if (!tag.look) {
    return (
      <span className="draw-tag" data-eid="pane.drawing.tag" data-side={tag.side} style={{ left, top, color: hue }}>
        {tag.rows.map((row) => (
          <span key={row}>{row}</span>
        ))}
      </span>
    );
  }
  if (tag.look === "letter" || tag.look === "chip") {
    return (
      <span className={tag.look === "chip" ? "draw-letter draw-chip" : "draw-letter"} data-eid="pane.drawing.letter" data-side={tag.side} style={tag.look === "chip" ? { left, top, background: hue, opacity } : { left, top, color: hue, opacity }}>
        {tag.look === "chip" ? tag.rows.map((row) => <span key={row}>{row}</span>) : tag.rows[0]}
      </span>
    );
  }
  const face = () => {
    const word = tag.rows[0] ?? "";
    if (tag.look === "emoji") return <span className="emoji">{word}</span>;
    if (tag.look === "icon" || tag.look === "sticker") {
      const Icon = (tag.look === "icon" ? ICONS : STICKERS)[word] ?? ICONS[word] ?? STICKERS[word];
      return Icon ? <Icon size={tag.look === "icon" ? 24 : 22} strokeWidth={tag.look === "icon" ? 1.75 : 2.25} aria-label={word} /> : <span>{word}</span>;
    }
    if (tag.look === "table")
      return (
        <table>
          <tbody>
            {tag.rows.map((row, r) => (
              <tr key={r}>
                {row.split("\t").map((cell, c) => (
                  <td key={c}>{cell}</td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      );
    return tag.rows.map((row, k) => <span key={k}>{row}</span>);
  };
  const wrapped = tag.text?.wrap === true;
  const label = (
    <button
      type="button"
      className="text-note draw-label"
      data-eid="pane.drawing.label"
      data-look={tag.look}
      data-side={tag.side}
      data-id={id}
      data-selected={selected}
      data-styled={tag.text ? true : undefined}
      data-wrap={wrapped || undefined}
      style={{ ...(wrapped ? {} : { left, top }), color: hue, opacity, ...(tag.text ? typed(tag.text) : {}) }}
    >
      {face()}
    </button>
  );
  if (!wrapped) return label;
  // Wrapped, the box keeps the left edge its words had on one line: their hidden copy sizes the frame centred on the point.
  return (
    <span className="draw-wrap" style={{ left, top, ...fontOf(tag.text!) }}>
      <span className="draw-ghost" aria-hidden>
        {tag.rows.join("\n")}
      </span>
      {label}
    </span>
  );
}
