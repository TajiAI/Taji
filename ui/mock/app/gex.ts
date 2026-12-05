// The `gex` scene's one part the chart does not draw yet: the plugin badge on the legend rows of the scripts `gex_net` and
// `gex_expiries`, which the chart badges only on a plugin layer. Mock only.
const BADGED = new Set(["GEX net", "GEX expiries"]);

export function mount(): void {
  setInterval(() => {
    for (const row of document.querySelectorAll<HTMLElement>(".lg-ind .r")) {
      if (!BADGED.has(row.dataset.name ?? "") || row.querySelector(".plug-badge")) continue;
      const badge = document.createElement("span");
      badge.className = "plug-badge";
      badge.dataset.eid = "gex-script-badge";
      badge.textContent = "taji-gex";
      row.querySelector(".nm")?.after(badge);
    }
  }, 250);
}
