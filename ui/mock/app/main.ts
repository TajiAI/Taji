// The app's own entry over the fake kernel. `?scene=<id>` picks the scene
// (Connections by default); its `url` and a nonce become the query `boot()` reads.
// `boot()` drops the whole query to a bare `/app/`; the replaceState below puts the scene
// back, so the address bar names it and a reload keeps it.
// The page's sheets first, in the app's entry's order (`src/sheets.ts`).
import "../../src/sheets";
import "../../src/agent/seat";
import { chooseBook } from "@taji/plugin/window";
import { install, refuseOfQuery, replayed, stallOfQuery } from "./kernel";
import { SCENES } from "./scenes";

const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 26_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.1 Mobile/15E148 Safari/604.1";

const want = new URLSearchParams(location.search).get("scene");
const scene = SCENES.find((s) => s.id === want) ?? SCENES[0]!;
if (new URLSearchParams(location.search).get("titlebar") === "1" && window === window.top) {
  const { titleBar } = await import("./titlebar");
  titleBar();
} else if (scene.phone && location.hostname === "localhost") {
  // The phone's page is on the arm's host, never a loopback name (`src/remote/unbooted.ts`); `*.localhost` still reaches this server.
  location.replace(location.href.replace("//localhost", "//taji.localhost"));
} else if (scene.phone?.offline) {
  location.replace("/app/offline.html");
} else {
// A phone's browser: Safari on an iPhone (the engine's own under reach's WebKit leg, not spoofed over), below the passkey floor when `old`.
if (scene.phone && !/iPhone/.test(navigator.userAgent)) Object.defineProperty(navigator, "userAgent", { value: IPHONE });
// An engine with no passkeys of its own (WebKit on Linux has no `PublicKeyCredential`) is given the floor's name, so a phone
// scene draws the fields a phone at the floor draws; no scene reaches the passkey sheet (`Scene.answers` end it first).
const passkeys = (globalThis as { PublicKeyCredential?: { parseCreationOptionsFromJSON?: unknown } }).PublicKeyCredential;
if (scene.phone?.old) delete passkeys?.parseCreationOptionsFromJSON;
else if (scene.phone && !(passkeys && "parseCreationOptionsFromJSON" in passkeys))
  Object.defineProperty(globalThis, "PublicKeyCredential", { configurable: true, value: Object.assign(passkeys ?? function PublicKeyCredential() {}, { parseCreationOptionsFromJSON: (options: unknown) => options }) });
// The scene's settings, under `__settings`.
scene.settings = {
  ...scene.settings,
  ...(window as { __settings?: Record<string, unknown> }).__settings,
};
// `?stall=` answers the reads late (kernel.ts `stallOfQuery`), over the scene's own.
const stall = new URLSearchParams(location.search).get("stall");
scene.stall = stallOfQuery(stall) ?? scene.stall;
// `?refuse=` answers them 500 `io` (kernel.ts `refuseOfQuery`), over the scene's own.
const refuse = new URLSearchParams(location.search).get("refuse");
scene.refuse = refuseOfQuery(refuse) ?? scene.refuse;
// `?frames=` serves a recorded chat (kernel.ts `replayed`), a path under /app/, over the scene's own `recorded`.
const recording = new URLSearchParams(location.search).get("frames") ?? scene.recorded;
if (recording) replayed(scene, await (await fetch(recording)).text());
// `?tree=` replaces the picked scene's tree with the JSON fetched from that path, before install.
const tree = new URLSearchParams(location.search).get("tree");
if (tree) scene.tree = await (await fetch(tree)).json();
install(scene);
const gl = new URLSearchParams(location.search).get("gl") === "1";
const view = new URLSearchParams(location.search).get("view");
const replace = history.replaceState.bind(history);
history.replaceState = (data, unused, url) => replace(data, unused, url === "/app/" ? `/app/?scene=${scene.id}${gl ? "&gl=1" : ""}${stall ? `&stall=${encodeURIComponent(stall)}` : ""}${refuse ? `&refuse=${encodeURIComponent(refuse)}` : ""}${recording && recording !== scene.recorded ? `&frames=${encodeURIComponent(recording)}` : ""}${view ? `&view=${encodeURIComponent(view)}` : ""}${tree ? `&tree=${encodeURIComponent(tree)}` : ""}` : url);
// A sheet scene (`url: "sheet/?form=…"`) is the sheet's page alone, drawn here in place of the app.
const solo = scene.url.startsWith("sheet/");
const query = new URLSearchParams(solo ? scene.url.slice("sheet/".length) : scene.url);
// A phone's own page has no nonce: `boot()` answers false.
if (!scene.phone || scene.phone.booted) query.set("n", "mock");
if (gl) query.set("gl", "1");
if (stall) query.set("stall", stall);
if (refuse) query.set("refuse", refuse);
if (view) query.set("view", view);
history.replaceState(null, "", `${scene.phone?.path ?? "/app/"}?${query}${scene.phone?.pair ? `#pair=${scene.phone.pair}` : ""}`);
if (scene.book) chooseBook(scene.book, (scene.tree.ui as { stage?: "paper" | "live" } | undefined)?.stage ?? "paper");
// Imported after the install and the query: its module body boots at once. The glyph sheet stands in for the app.
if (scene.id === "glyphs-sheet") await import("./glyphs");
else if (scene.id === "flags-sheet") await import("./flagsheet");
else if (solo) await import("../../src/sheet/main");
else {
  // Before the app's entry, whose boot renders at once: a plugin is registered before the first render.
  if (scene.plugin) (await import("@taji/plugin/host")).register([(await scene.plugin()).default]);
  await import("../../src/main");
}
// After the app's boot: its wide-gamut tokens are inline on the root too, and the scene's must win.
for (const [name, value] of Object.entries(scene.css ?? {})) document.documentElement.style.setProperty(name, value);
if (scene.id === "gex") (await import("./gex")).mount();
if (scene.id.startsWith("site-")) {
  (await import("./site/film")).mount(scene.film ?? {});
  const overlay = await import("./site/overlay");
  overlay.levels();
  overlay.printable();
  (await import("./site/marks")).markProviders();
}
if (scene.id === "display-p3") {
  const row = document.createElement("div");
  row.style.cssText = "position:fixed;left:8px;bottom:8px;z-index:99;display:flex;gap:4px;pointer-events:none";
  row.dataset.eid = "vivid-swatches";
  for (const token of ["--up", "--down", "--accent", "--money", "--up-list", "--flag-red", "--flag-blue", "--flag-green", "--flag-orange", "--flag-purple", "--flag-cyan", "--flag-pink", "--st-open", "--st-pre", "--st-night"]) {
    const swatch = document.createElement("div");
    swatch.style.cssText = `width:36px;height:24px;background:var(${token})`;
    row.append(swatch);
  }
  document.body.append(row);
}
// The mock's own mounts are done: a driver calling `__film` waits for this, as the page's load comes before them.
document.documentElement.dataset.booted = "";
}
