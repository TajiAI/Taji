// Mirrors the IDLE / ASKING constants in window/src/sheet.ts.
const IDLE = "Taji";
const ASKING = "Taji is asking";

export function titleBar(): void {
  document.documentElement.style.cssText = "height:100%;margin:0";
  document.body.style.cssText = "height:100%;margin:0;display:flex;flex-direction:column;overflow:hidden";

  const bar = document.createElement("div");
  bar.dataset.eid = "mock.titlebar";

  const lights = document.createElement("div");
  lights.style.cssText = "position:absolute;left:8px;top:50%;transform:translateY(-50%);display:flex;gap:8px;align-items:center";
  for (const color of ["#ff5f57", "#febc2e", "#28c840"]) {
    const dot = document.createElement("span");
    dot.style.cssText = `width:12px;height:12px;border-radius:50%;background:${color};display:block`;
    lights.append(dot);
  }

  const title = document.createElement("div");
  title.dataset.eid = "mock.titlebar.title";
  title.textContent = IDLE;

  bar.style.cssText = "position:relative;height:28px;flex:none;box-sizing:border-box;display:flex;align-items:center;justify-content:center;user-select:none;background:#2c2c2e;border-bottom:1px solid #000";
  title.style.cssText = "font:700 13px/28px -apple-system,system-ui;color:rgba(255,255,255,.85);margin:0";

  bar.append(lights, title);

  const url = new URL(location.href);
  url.searchParams.delete("titlebar");
  const frame = document.createElement("iframe");
  frame.src = url.toString();
  frame.style.cssText = "flex:1;width:100%;border:0;display:block";

  document.body.replaceChildren(bar, frame);

  setInterval(() => {
    const doc = frame.contentDocument;
    const sheet = doc?.querySelector<HTMLIFrameElement>("iframe.mock-sheet");
    const asking = Boolean(sheet && sheet.style.visibility === "visible" && doc?.activeElement === sheet);
    const next = asking ? ASKING : IDLE;
    if (title.textContent !== next) title.textContent = next;
  }, 100);
}
