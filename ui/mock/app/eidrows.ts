// `eiddump.ts`'s pinned host, rows and settle rule, each run in the page (`addInitScript`, `page.evaluate`: each closes
// over nothing).

/** What the page reads off its host, fixed. The platform is a Mac's, as the scenes are written: off one, the keymap reads
 *  ⌘ as Ctrl, so a scene's `Meta+…` would do nothing. Every random is seeded, each from its own stream, so the frames that
 *  draw art do not shift the ones that draw words. */
export function pinHost(): void {
  Object.defineProperties(navigator, { platform: { value: "MacIntel" }, userAgentData: { value: undefined } });
  const stream = (seed: number) => () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const art = stream(1);
  const words = stream(2);
  Math.random = art;
  crypto.getRandomValues = ((view: ArrayBufferView) => {
    const bytes = new Uint8Array(view.buffer, view.byteOffset, view.byteLength);
    for (let i = 0; i < bytes.length; i++) bytes[i] = Math.floor(words() * 256);
    return view;
  }) as typeof crypto.getRandomValues;
  crypto.randomUUID = (() => {
    const hex = Array.from({ length: 32 }, () => Math.floor(words() * 16).toString(16));
    hex[12] = "4";
    hex[16] = "89ab"[Math.floor(words() * 4)]!;
    return `${hex.slice(0, 8).join("")}-${hex.slice(8, 12).join("")}-${hex.slice(12, 16).join("")}-${hex.slice(16, 20).join("")}-${hex.slice(20).join("")}`;
  }) as typeof crypto.randomUUID;
}

/** Every animation finished; an endless one cannot finish, so it rests at its first frame. */
export function calmAnimations(): void {
  for (const animation of document.getAnimations()) {
    if (animation.effect?.getComputedTiming().endTime === Infinity) {
      animation.pause();
      animation.currentTime = 0;
    } else animation.finish();
  }
}

/** One row per `[data-eid]` element, `path tag classes children sha256`, each eid-less parent a row too (`path^`). With
 *  `root` (a selector), only that element and what it holds, its own parent left out; the paths start at it. Without one,
 *  the same rows inside every same-origin iframe document after the page's own (a sandboxed frame has no
 *  `contentDocument`: skipped), each frame's paths starting at its own document, the `#k` counter shared. With `props`
 *  each row gains a sixth column: JSON of every computed property by name plus `@tag @classes @children @x @y @w @h`
 *  (the box, 2 decimals). Fonts ready, two frames, then the same rows three times `gap` ms apart. */
export async function settledRows({ root, tries, gap, props }: { root: string | null; tries: number; gap: number; props?: boolean }): Promise<string[][]> {
  const hex = async (text: string) =>
    [...new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text)))].map((byte) => byte.toString(16).padStart(2, "0")).join("");
  const describe = async (el: Element) => {
    const computed = (el.ownerDocument.defaultView as Window).getComputedStyle(el);
    // Custom properties come in an order that differs from one Chrome process to the next: by name, all of them kept.
    const names = Array.from({ length: computed.length }, (_, i) => computed[i]!).sort();
    const all = names.map((name) => `${name}:${computed.getPropertyValue(name)};`).join("");
    const tag = el.localName;
    const classes = [...el.classList].sort().join(" ");
    const children = String(el.childElementCount);
    const row = [tag, classes, children, await hex(all)];
    if (!props) return row;
    const box = el.getBoundingClientRect();
    const held: Record<string, string> = {};
    for (const name of names) held[name] = computed.getPropertyValue(name);
    Object.assign(held, {
      "@tag": tag,
      "@classes": classes,
      "@children": children,
      "@x": box.x.toFixed(2),
      "@y": box.y.toFixed(2),
      "@w": box.width.toFixed(2),
      "@h": box.height.toFixed(2),
    });
    return [...row, JSON.stringify(held)];
  };
  // The rows as the page stands, in document order.
  const read = () => {
    const seen = new Map<string, number>();
    const rows: Promise<string[]>[] = [];
    const walk = (doc: Document, top: Element | null) => {
      const els = top === null ? [...doc.querySelectorAll("[data-eid]")] : [top, ...top.querySelectorAll("[data-eid]")];
      const paths = new Map<Element, string>();
      for (const el of els) {
        let up = el.parentElement;
        while (up && !paths.has(up)) up = up.parentElement;
        const base = up ? `${paths.get(up)}/${el.getAttribute("data-eid")}` : el.getAttribute("data-eid")!;
        const n = seen.get(base) ?? 0;
        seen.set(base, n + 1);
        const path = n ? `${base}#${n}` : base;
        paths.set(el, path);
        rows.push(describe(el).then((row) => [path, ...row]));
        if (el !== top && el.parentElement && !el.parentElement.hasAttribute("data-eid")) rows.push(describe(el.parentElement).then((row) => [`${path}^`, ...row]));
      }
      if (root !== null) return;
      for (const frame of doc.querySelectorAll("iframe")) if (frame.contentDocument) walk(frame.contentDocument, null);
    };
    walk(document, root === null ? null : document.querySelector(root));
    return Promise.all(rows);
  };
  await document.fonts.ready;
  const frames = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
  await frames();
  let last = JSON.stringify(await read());
  let agreed = 0;
  for (let i = 0; i < tries; i++) {
    await new Promise((done) => setTimeout(done, gap));
    await frames();
    const now = JSON.stringify(await read());
    // Three equal reads: a page whose frames stall under load (a menu's check still gliding) agrees twice only by standing still.
    agreed = now === last ? agreed + 1 : 0;
    if (agreed === 2) return JSON.parse(now) as string[][];
    last = now;
  }
  throw new Error(`no three dumps ${gap} ms apart agreed in ${tries} tries`);
}
