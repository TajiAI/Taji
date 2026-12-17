// The `glyphs-sheet` scene: every strip glyph at the strip's 28px, then at 56px, which is how 2× paints it.
import { Fragment } from "react";
import { createRoot } from "react-dom/client";
import "@taji/kit/fonts.css";
import "@taji/kit/tokens.css";
import "@taji/kit/base.css";
import * as glyphs from "@taji/kit/ui/glyphs";

const all = Object.entries(glyphs) as [string, glyphs.Glyph][];
createRoot(document.getElementById("root")!).render(
  <div style={{ display: "grid", gridTemplateColumns: "repeat(5, 28px 56px 120px)", alignContent: "start", columnGap: 12, rowGap: 8, alignItems: "center", padding: 16, minHeight: "100%", background: "var(--ground)", color: "var(--ink)" }}>
    {all.map(([name, Glyph]) => (
      <Fragment key={name}>
        <Glyph />
        <Glyph size={56} />
        <span style={{ color: "var(--ink-2)" }}>{name}</span>
      </Fragment>
    ))}
  </div>,
);
