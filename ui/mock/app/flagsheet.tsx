// The `flags-sheet` scene: every country's flag at the 18px and 24px on the ground, and at 24px on the
// light ground of Sources' current row, by Hotlists region, then a code with no art.
import { createRoot } from "react-dom/client";
import "@taji/kit/fonts.css";
import "@taji/kit/tokens.css";
import "@taji/kit/base.css";
import { REGIONS } from "../../../plugins/watchlist/ui/hotlists";
import CountryFlag from "@taji/kit/ui/CountryFlag";

const sections: [string, [string, string][]][] = [
  ...REGIONS.map(([region, countries]): [string, [string, string][]] => [region, countries.map(([name]) => [name, name])]),
  ["A code with no art", [["XX", "XX (no art)"]]],
];
createRoot(document.getElementById("root")!).render(
  <div data-eid="flags.sheet" style={{ minHeight: "100%", padding: "8px 16px", background: "var(--ground)", color: "var(--ink)" }}>
    {sections.map(([title, list]) => (
      <section key={title}>
        <div style={{ padding: "8px 0 4px", fontSize: "var(--fs-section)", textTransform: "uppercase", color: "var(--ink-2)" }}>{title}</div>
        <div style={{ display: "grid", gridTemplateColumns: "repeat(9, 1fr)", gap: 4 }}>
          {list.map(([country, name]) => (
            <div key={country} data-eid="flags.cell" style={{ display: "grid", justifyItems: "center", gap: 2 }}>
              <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                <CountryFlag country={country} size={18} />
                <CountryFlag country={country} size={24} />
                <span style={{ display: "flex", padding: 3, borderRadius: "var(--r-menu)", background: "var(--ink-on)" }}>
                  <CountryFlag country={country} size={24} />
                </span>
              </div>
              <span style={{ fontSize: "var(--fs-micro)", color: "var(--ink-2)", whiteSpace: "nowrap" }}>{name}</span>
            </div>
          ))}
        </div>
      </section>
    ))}
  </div>,
);
