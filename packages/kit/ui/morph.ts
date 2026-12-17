// A content change as particles: the
// old content is sampled from its own pixels into a point cloud, the cloud
// flies into the new content's shape, and over the flight's last stretch it
// dissolves as the real DOM fades in beneath, so it never rests as dots.
// Particles exist only during the change; at rest the text is real DOM and the renderer is parked, asking no frame.
import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { flushSync } from "react-dom";
import type { Cloud, Pt } from "./cloud";

/** Bleed above and below the sampled band, so a swirling point is not cut at the edge. */
const PAD = 40;
/** Supersampling for the offscreen draw. */
const SS = 2;
/** One point per STEP CSS pixels each way: a calm cloud, not every pixel. */
const STEP = 2;
const FLY = 0.75;
/** The first load forms out of a random cloud, slower. */
const INTRO = 2.4;
/** Nothing is hidden for the intro longer than this (ms): content whose data or cloud is slow shows plainly. */
const WARM = 3000;

type Sample = { pts: Pt[]; W: number; H: number };

const visible = (el: Element) => el.getClientRects().length > 0;
/** A wide-gamut screen: the content is sampled, and the cloud drawn, in Display-P3, so a vivid token keeps its colour. */
const wide = () => matchMedia("(color-gamut: p3)").matches;
const clear = (color: string) => color === "transparent" || /rgba?\(.*,\s*0\)$/.test(color);

/**
 * Draws `root` into points: row rules, text word by word in its own computed
 * font and colour, images, and round marks (`.glyph`, `.dot`). `top` is the
 * band's start below `root`'s top edge; the band runs `height` down.
 */
function sample(root: HTMLElement, top: number, height: number): Sample {
  const box = root.getBoundingClientRect();
  const W = Math.ceil(box.width);
  const H = Math.ceil(height + PAD * 2);
  const off = document.createElement("canvas");
  off.width = W * SS;
  off.height = H * SS;
  const c = off.getContext("2d", { willReadFrequently: true, colorSpace: wide() ? "display-p3" : "srgb" })!;
  c.setTransform(SS, 0, 0, SS, 0, 0);
  const X = (x: number) => x - box.left;
  const Y = (y: number) => y - box.top - top + PAD;

  root.querySelectorAll("tr").forEach((tr) => {
    const cell = tr.firstElementChild;
    if (!cell || !visible(tr)) return;
    const style = getComputedStyle(cell);
    if (parseFloat(style.borderBottomWidth) === 0 || clear(style.borderBottomColor)) return;
    const r = tr.getBoundingClientRect();
    c.fillStyle = style.borderBottomColor;
    c.fillRect(X(r.left), Y(r.bottom) - 1, r.width, 1);
  });

  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const range = document.createRange();
  c.textBaseline = "middle";
  for (let node: Node | null; (node = walker.nextNode()); ) {
    const text = node as Text;
    const parent = text.parentElement;
    if (!text.data.trim() || !parent || !visible(parent)) continue;
    const style = getComputedStyle(parent);
    if (style.visibility === "hidden" || style.opacity === "0") continue;
    c.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
    c.letterSpacing = style.letterSpacing === "normal" ? "0px" : style.letterSpacing;
    c.fillStyle = style.color;
    const upper = style.textTransform === "uppercase";
    // Word by word, so a wrapped line lands where the browser broke it.
    for (const word of text.data.matchAll(/\S+/g)) {
      range.setStart(text, word.index);
      range.setEnd(text, word.index + word[0].length);
      const r = range.getBoundingClientRect();
      if (r.bottom < box.top + top || r.top > box.top + top + height) continue;
      c.fillText(upper ? word[0].toUpperCase() : word[0], X(r.left), Y(r.top + r.height / 2));
    }
  }
  // A field's value is no text node: the pane legend's symbol is one.
  root.querySelectorAll("input").forEach((input) => {
    if (!input.value || !visible(input)) return;
    const style = getComputedStyle(input);
    const r = input.getBoundingClientRect();
    c.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
    c.fillStyle = style.color;
    c.fillText(style.textTransform === "uppercase" ? input.value.toUpperCase() : input.value, X(r.left), Y(r.top + r.height / 2));
  });
  c.letterSpacing = "0px";

  root.querySelectorAll("img").forEach((img) => {
    // A failed load is `complete` too, and drawing it throws: a logo whose keys all 404 shows its letter instead.
    if (!img.complete || img.naturalWidth === 0 || !visible(img)) return;
    const r = img.getBoundingClientRect();
    c.drawImage(img, X(r.left), Y(r.top), r.width, r.height);
  });
  root.querySelectorAll<HTMLElement>(".glyph, .dot").forEach((mark) => {
    if (!visible(mark)) return;
    const r = mark.getBoundingClientRect();
    const style = getComputedStyle(mark);
    const x = X(r.left + r.width / 2);
    const y = Y(r.top + r.height / 2);
    c.beginPath();
    c.arc(x, y, Math.max(1, r.width / 2), 0, Math.PI * 2);
    if (!clear(style.backgroundColor)) {
      c.fillStyle = style.backgroundColor;
      c.fill();
    } else if (parseFloat(style.borderTopWidth) > 0) {
      c.strokeStyle = style.borderTopColor;
      c.lineWidth = parseFloat(style.borderTopWidth);
      c.stroke();
    }
  });

  const d = c.getImageData(0, 0, off.width, off.height).data;
  const pts: Pt[] = [];
  for (let y = 0; y < off.height; y += SS * STEP) {
    for (let x = 0; x < off.width; x += SS * STEP) {
      const i = (y * off.width + x) * 4;
      const a = d[i + 3]!;
      if (a < 70) continue;
      // ±0.2 px jitter so the pixel grid never shows
      pts.push([x / SS + (Math.random() - 0.5) * 0.4, y / SS + (Math.random() - 0.5) * 0.4, d[i]! / 255, d[i + 1]! / 255, d[i + 2]! / 255, a / 255]);
    }
  }
  return { pts, W, H };
}

/** Three loads with the first flight, not the page: a cloud is made only where a content changes. */
const createCloud = (canvas: HTMLCanvasElement): Promise<Cloud> => import("./cloud").then((cloud) => cloud.createCloud(canvas, wide()));

const nextFrame = () => new Promise((done) => requestAnimationFrame(done));
const still = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

/** The part of `content` on screen, as `sample` takes it: off-screen pixels would fly unseen. */
const bandOf = (inner: HTMLElement) => {
  const rect = inner.getBoundingClientRect();
  const top = Math.max(0, -rect.top);
  return { top, band: (h: number) => Math.max(0, Math.min(h, window.innerHeight - rect.top) - top) };
};

/**
 * What `inner` shows before `mutate`, then `mutate` committed. A sample that throws commits plainly: the change lands
 * without its flight, and the page is left as no flight held it (a flight this one cut leaves `inner` faded, `gl`
 * shown and `stage` at its height).
 */
function sampled(stage: HTMLElement, inner: HTMLElement, gl: HTMLCanvasElement, top: number, band: (h: number) => number, mutate: () => void): Sample | null {
  let old: Sample | null = null;
  try {
    old = sample(inner, top, band(inner.offsetHeight));
  } catch (e) {
    console.warn("morph:", e);
    inner.style.transition = "";
    inner.style.opacity = "";
    gl.hidden = true;
    stage.style.height = "";
  } finally {
    flushSync(mutate);
  }
  return old;
}

/** Flies `cloud` to what `inner` shows now, from `from` (null: the random cloud); `cut` is true once a later morph owns the page. */
async function play(
  stage: HTMLElement,
  inner: HTMLElement,
  gl: HTMLCanvasElement,
  cloud: () => Cloud | null | Promise<Cloud | null>,
  from: Sample | null,
  top: number,
  band: (h: number) => number,
  cut: () => boolean,
) {
  try {
    inner.style.transition = "none";
    inner.style.opacity = "0";
    await nextFrame();
    if (cut()) return;
    const next = sample(inner, top, band(inner.offsetHeight));
    const H = Math.max(from?.H ?? 0, next.H);
    gl.style.top = `${top - PAD}px`;
    gl.style.height = `${H}px`;
    gl.hidden = false;
    if (from) stage.style.height = `${inner.offsetHeight}px`;
    const one = await cloud();
    if (!one || cut()) return;
    await one.fly(from ? from.pts : scatter(next), next.pts, next.W, H, from ? FLY : INTRO, (o) => {
      // A cut flight's last frames are not the page's: the morph that cut it owns `inner` now.
      if (!cut()) inner.style.opacity = String(o);
    });
  } catch (e) {
    // The change is committed: it shows plainly, without the flight.
    console.warn("morph:", e);
  } finally {
    // A cut leaves the page to the morph that cut it.
    if (!cut()) {
      inner.style.transition = "";
      inner.style.opacity = "";
      gl.hidden = true;
      stage.style.height = "";
    }
  }
}

/** Whether `content` is hidden for the intro: from mount, unless it is a frame (`framed`), then from `ready` (`readied`) until the intro; never under reduced motion. */
export const veiled = (readied: boolean, framed: boolean, reduced: boolean): boolean => !reduced && (readied || !framed);

/** Shows `content` as it is: its intro has run, or never will. */
function revealIn(content: RefObject<HTMLElement | null>, introduced: RefObject<boolean>): void {
  introduced.current = true;
  if (content.current) content.current.style.opacity = "";
}

/** A random elliptical cloud over the band, unlit, one point per point of `to`. */
const scatter = (to: Sample): Pt[] =>
  to.pts.map((p) => {
    const a = Math.random() * Math.PI * 2;
    const r = Math.pow(Math.random(), 0.6) * Math.hypot(to.W, to.H) * 0.6;
    return [to.W / 2 + Math.cos(a) * r, to.H / 2 + Math.sin(a) * r * 0.7, p[2]!, p[3]!, p[4]!, 0, 0.5 + Math.random() * 2.2];
  });

/**
 * `morph(mutate)` commits `mutate` at once and plays the change as particles:
 * `box` keeps the old height and eases to the new one, `content` is what is
 * sampled and faded, `canvas` draws the cloud. A request during a morph cuts
 * it and flies from what is committed, so a click never waits. Once `ready`
 * (the content has its data), the first load forms out of a random cloud.
 * `framed`: what `content` shows before `ready` is the panel's empty frame,
 * shown until then; anything else is hidden from mount. Reduced motion, or no
 * WebGPU or WebGL2, commits without the cloud.
 */
export function useMorph(
  box: RefObject<HTMLElement | null>,
  content: RefObject<HTMLElement | null>,
  canvas: RefObject<HTMLCanvasElement | null>,
  ready: boolean,
  framed = false,
): (mutate: () => void) => void {
  // State starts the intro; the ref serves a caller holding an older `morph` (a key handler).
  const [sky, setSky] = useState<Cloud | null>(null);
  const skyRef = useRef<Cloud | null>(null);
  const turn = useRef(0);
  const introduced = useRef(false);
  const readied = useRef(false);
  /** When the content was first hidden for the intro (ms, `performance.now()`), null while it shows. */
  const hidden = useRef<number | null>(null);
  const reveal = () => revealIn(content, introduced);

  // Hidden until the intro forms it, so what it holds never shows, vanishes and re-forms; a frame holds nothing, so it shows.
  useLayoutEffect(() => {
    readied.current ||= ready;
    if (introduced.current || !content.current) return;
    const hide = veiled(readied.current, framed, still());
    if (hide) hidden.current ??= performance.now();
    content.current.style.opacity = hide ? "0" : "";
  }, [content, ready, framed]);

  // However long its data takes, the intro forms it once it lands; only a wait past WARM while hidden shows it plainly.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `reveal` reads refs only
  useEffect(() => {
    if (introduced.current || hidden.current === null) return;
    const late = window.setTimeout(() => !introduced.current && reveal(), hidden.current + WARM - performance.now());
    return () => window.clearTimeout(late);
  }, [ready, framed]);

  useEffect(() => {
    let live = true;
    let made: Cloud | null = null;
    if (canvas.current && !still()) {
      createCloud(canvas.current)
        .then((one) => {
          made = one;
          if (live) {
            skyRef.current = one;
            setSky(one);
          }
          else one.dispose();
        })
        .catch(() => revealIn(content, introduced));
    } else revealIn(content, introduced);
    return () => {
      live = false;
      skyRef.current = null;
      setSky(null);
      made?.dispose();
    };
  }, [canvas, content]);

  /** Flies to what `content` shows now, from `from` (null: the random cloud). */
  const fly = (from: Sample | null, top: number, band: (h: number) => number, mine: number) =>
    play(box.current!, content.current!, canvas.current!, () => skyRef.current, from, top, band, () => turn.current !== mine);

  // biome-ignore lint/correctness/useExhaustiveDependencies: `fly` reads refs only
  useEffect(() => {
    if (!sky || !ready || introduced.current || !box.current || !content.current || !canvas.current) return;
    introduced.current = true;
    const { top, band } = bandOf(content.current);
    void fly(null, top, band, ++turn.current);
  }, [sky, ready]);

  return (mutate) => {
    const stage = box.current;
    const inner = content.current;
    const one = skyRef.current;
    if (!stage || !inner || inner.offsetWidth === 0 || !canvas.current || !one || still()) {
      mutate();
      return;
    }
    one.stop();
    introduced.current = true;
    const mine = ++turn.current;
    const { top, band } = bandOf(inner);
    stage.style.height = `${stage.offsetHeight}px`;
    const old = sampled(stage, inner, canvas.current, top, band, mutate);
    if (old) void fly(old, top, band, mine);
  };
}

/**
 * `useMorph` for a surface that changes rarely and sits beside copies of itself
 * (the pane legend): no intro, and no GPU held at rest — each call makes its
 * own canvas and cloud and frees both when it lands or is cut.
 */
export function useFlight(box: RefObject<HTMLElement | null>, content: RefObject<HTMLElement | null>): (mutate: () => void) => void {
  const turn = useRef(0);
  const live = useRef<{ cloud: Promise<Cloud | null>; gl: HTMLCanvasElement } | null>(null);
  const free = () => {
    const was = live.current;
    live.current = null;
    if (!was) return;
    was.gl.remove();
    void was.cloud.then((one) => {
      one?.stop();
      one?.dispose();
    });
  };
  useEffect(() => free, []);

  return (mutate) => {
    const stage = box.current;
    const inner = content.current;
    if (!stage || !inner || inner.offsetWidth === 0 || still()) {
      mutate();
      return;
    }
    free();
    const mine = ++turn.current;
    const gl = document.createElement("canvas");
    gl.className = "morph-gl";
    gl.hidden = true;
    stage.append(gl);
    const cloud = createCloud(gl).catch(() => null);
    const flight = { cloud, gl };
    live.current = flight;
    const { top, band } = bandOf(inner);
    stage.style.height = `${stage.offsetHeight}px`;
    const old = sampled(stage, inner, gl, top, band, mutate);
    if (!old) return free();
    void play(stage, inner, gl, () => cloud, old, top, band, () => turn.current !== mine).finally(() => {
      if (live.current === flight) free();
    });
  };
}
