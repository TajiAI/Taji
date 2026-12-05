// The agent's orb (visual contract: ui/mock/phone/skeleton.html): a sphere black at the top and clear
// toward its foot, ribbons of light flowing through its middle, under liquikit's lens. `LiveOrb` draws it on a canvas, the
// phone bar's orb and the window composer's; `Orb` is its still CSS likeness (orb.css), each pane head's Ask, so a grid of
// panes holds no canvas of its own.
import { useReducedMotion } from "motion/react";
import { Fragment, useEffect, useId, useMemo, useRef, type CSSProperties } from "react";
import { generateLensMap, type LensProfile } from "@taji/kit/liquikit/glass/optics";
import { defaultLens } from "@taji/kit/liquikit/glass/presets";
import "./orb.css";

export default function Orb({ size }: { size: number }) {
  return <span className="orb" style={{ "--orb": `${size}px` } as CSSProperties} aria-hidden="true" />;
}

const LENS: LensProfile = {
  ...defaultLens,
  ior: 1.52,
  dispersion: 0.3,
  thickness: 12,
  base: 0,
  bevel: 14,
  bevelProfile: 2,
  maxSlope: 6,
  magnification: 1.18,
  environment: 1.2,
  rimLight: 0.55,
  rimShadow: 0.12,
  roughness: 0.28,
  specularStrength: 1.1,
  backLight: 0.45,
  lightAngle: 115,
  lightElevation: 30,
  shadingStrength: 1.1,
};

type Stop = [number, [number, number, number, number]];
/** Each ribbon: phase, speed, waves across, sway (of the radius) and its colour stops left to right. Blue from the left,
 *  amber from the right, Taji's soft gold through the middle, violet beneath. */
const RIBBONS: [number, number, number, number, Stop[]][] = [
  [0, 1.15, 1, 0.2, [[0, [40, 110, 255, 0]], [0.14, [60, 140, 255, 1]], [0.5, [190, 220, 255, 1]], [0.78, [255, 255, 255, 0.7]], [1, [255, 255, 255, 0]]]],
  [2.1, -0.95, 1.2, 0.17, [[0, [255, 255, 255, 0]], [0.25, [255, 250, 240, 0.7]], [0.55, [255, 214, 160, 1]], [0.86, [255, 120, 40, 1]], [1, [255, 80, 30, 0]]]],
  [1.1, 0.85, 1.4, 0.14, [[0, [216, 180, 106, 0]], [0.25, [216, 180, 106, 0.9]], [0.5, [226, 192, 120, 1]], [0.75, [216, 180, 106, 0.9]], [1, [216, 180, 106, 0]]]],
  [4.2, 0.7, 0.8, 0.24, [[0, [150, 90, 255, 0]], [0.3, [170, 110, 255, 0.55]], [0.7, [255, 110, 190, 0.5]], [1, [255, 110, 190, 0]]]],
];
/** The body, black at the top to clear at the foot: offset, r, g, b, alpha. */
const BODY: [number, number, number, number, number][] = [
  [0, 0, 0, 0, 0.97],
  [0.4, 1, 1, 3, 0.93],
  [0.62, 4, 5, 9, 0.58],
  [0.84, 8, 10, 16, 0.1],
  [1, 8, 10, 16, 0],
];

/** At most 30 frames a second: the canvas shares the frame with the charts. */
const FRAME_MS = 33;

type Look = { ground: string; edge: string; line: string; grey: boolean; working: boolean; solid: boolean };

/** One frame at time `t` on a canvas `side` px square, the orb (radius `r`) at its centre: the flat surface it sits on
 *  (`--orb-ground`, and its top line `--orb-edge` under the orb's top), the body, then the ribbons, white where they cross. */
function paint(g: CanvasRenderingContext2D, side: number, r: number, t: number, look: Look) {
  const c = side / 2;
  const lum = (look.working ? 1 : 0.86) + 0.12 * Math.sin(t * 1.3 + 1);
  const rgb = (red: number, green: number, blue: number, a: number) => {
    if (look.grey) red = green = blue = Math.round((red * 0.3 + green * 0.59 + blue * 0.11) * 0.55);
    return `rgb(${red} ${green} ${blue} / ${a})`;
  };
  g.fillStyle = look.ground;
  g.fillRect(0, 0, side, side);
  if (look.edge) {
    g.fillStyle = look.line;
    g.fillRect(0, c - r + parseFloat(look.edge), side, 1);
  }
  const body = g.createLinearGradient(0, c - r, 0, c + r);
  for (const [at, red, green, blue, a] of BODY) body.addColorStop(at, `rgb(${red} ${green} ${blue} / ${look.solid ? 1 : a})`);
  g.fillStyle = body;
  g.beginPath();
  g.arc(c, c, r, 0, 2 * Math.PI);
  g.fill();
  g.save();
  g.clip();
  g.globalCompositeOperation = "lighter";
  const mid = c + r * 0.12;
  const sway = look.working ? 1.35 : 1;
  for (const [phase, speed, waves, amp, stops] of RIBBONS) {
    const across = g.createLinearGradient(c - r, 0, c + r, 0);
    for (const [at, [red, green, blue, a]] of stops) across.addColorStop(at, rgb(red, green, blue, a * lum));
    g.fillStyle = across;
    // a wide faint glow under a narrow bright core, each tapering to nothing at the rim
    for (const [thick, a] of [[r * 0.2, 0.2], [r * 0.085, 0.5], [r * 0.026, 1]] as const) {
      const points: [number, number, number][] = [];
      for (let i = 0; i <= 36; i++) {
        const u = i / 18 - 1;
        const env = Math.cos((u * Math.PI) / 2) ** 1.4;
        const y = mid + env * r * amp * sway * Math.sin(waves * u * Math.PI + phase + t * speed);
        points.push([c + u * r, y, env * thick * (0.8 + 0.2 * Math.sin(t * speed * 0.7 + phase + u * 3))]);
      }
      g.globalAlpha = a;
      g.beginPath();
      points.forEach(([x, y, h], i) => (i ? g.lineTo(x, y - h) : g.moveTo(x, y - h)));
      for (const [x, y, h] of points.toReversed()) g.lineTo(x, y + h);
      g.fill();
    }
    g.globalAlpha = 1;
  }
  g.restore();
}

/** The live orb. `live` flows the ribbons, faster while `working`; `link` (the device unreachable) is one still grey frame,
 *  as reduced motion is one still frame of the state. A hidden page stops it. */
export function LiveOrb({ size, live, working = false, link = false }: { size: number; live: boolean; working?: boolean; link?: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const still = useReducedMotion() ?? false;
  const id = `orb-lens${useId()}`;
  const r = size / 2;
  const dpr = devicePixelRatio || 1;
  const lens = useMemo(() => generateLensMap({ halfWidth: r, halfHeight: r, borderRadius: r }, LENS, dpr), [r, dpr]);
  // the canvas reaches past the orb by the lens's furthest bend, so the rim has something to bend in
  const pad = Math.ceil((lens?.displacement ?? 0) / 2) + 2;
  const side = size + 2 * pad;
  const t = useRef(1.2);
  const run = live && !link && !still;
  useEffect(() => {
    const el = canvas.current!;
    // WebKit refuses a 2D context past its canvas memory limit.
    const g = el.getContext("2d");
    if (!g) return;
    el.width = el.height = Math.round(side * dpr);
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    const css = getComputedStyle(el);
    const look: Look = {
      ground: css.getPropertyValue("--orb-ground"),
      edge: css.getPropertyValue("--orb-edge"),
      line: css.getPropertyValue("--line"),
      grey: link,
      working,
      solid: matchMedia("(prefers-reduced-transparency: reduce)").matches,
    };
    paint(g, side, r, t.current, look);
    if (!run) return;
    let raf = 0;
    let at = 0;
    const frame = (now: number) => {
      raf = requestAnimationFrame(frame);
      if (now - at < FRAME_MS) return;
      t.current += Math.min(0.1, (now - at) / 1000) * (working ? 2.4 : 1);
      at = now;
      paint(g, side, r, t.current, look);
    };
    const seen = () => {
      if (document.hidden) {
        cancelAnimationFrame(raf);
        raf = 0;
      } else if (!raf) raf = requestAnimationFrame(frame);
    };
    seen();
    document.addEventListener("visibilitychange", seen);
    return () => {
      cancelAnimationFrame(raf);
      document.removeEventListener("visibilitychange", seen);
    };
  }, [side, r, dpr, run, working, link]);
  return (
    <span className="orb-live" style={{ "--orb": `${size}px`, "--orb-lens": lens ? `url(#${id})` : "none" } as CSSProperties} aria-hidden="true">
      <canvas ref={canvas} style={{ width: side, height: side }} />
      {lens && <Lens id={id} side={side} pad={pad} size={size} map={lens.url} light={lens.light} displacement={lens.displacement} chroma={lens.chroma} />}
    </span>
  );
}

const ONLY = ["1 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 0 1", "0 0 0 0 0  0 1 0 0 0  0 0 0 0 0  0 0 0 0 1", "0 0 0 0 0  0 0 0 0 0  0 0 1 0 0  0 0 0 0 1"];

/** liquikit's lens chain (glass.tsx `LensPrimitives`: split, dished and shaded) in the canvas's own pixels: three
 *  displacement passes at the chroma's strengths split the rim's colour, a binomial blur softens the bend, and the light
 *  lies hard-light over it. */
function Lens({ id, side, pad, size, map, light, displacement, chroma }: { id: string; side: number; pad: number; size: number; map: string; light: string; displacement: number; chroma: [number, number, number] }) {
  return (
    <svg width="0" height="0" aria-hidden="true">
      <filter id={id} filterUnits="userSpaceOnUse" primitiveUnits="userSpaceOnUse" colorInterpolationFilters="sRGB" x="0" y="0" width={side} height={side}>
        <feFlood floodColor="rgb(128,128,0)" result="mapGround" />
        <feImage href={map} x={pad} y={pad} width={size} height={size} preserveAspectRatio="none" result="map0" />
        <feMerge result="map">
          <feMergeNode in="mapGround" />
          <feMergeNode in="map0" />
        </feMerge>
        {chroma.map((k, i) => (
          <Fragment key={i}>
            <feDisplacementMap in="SourceGraphic" in2="map" scale={displacement * k} xChannelSelector="R" yChannelSelector="G" result={`bent${i}`} />
            <feColorMatrix in={`bent${i}`} type="matrix" values={ONLY[i]} result={`only${i}`} />
          </Fragment>
        ))}
        <feComposite in="only0" in2="only1" operator="arithmetic" k2="1" k3="1" result="rg" />
        <feComposite in="rg" in2="only2" operator="arithmetic" k2="1" k3="1" result="rgb" />
        <feComposite in="rgb" in2="bent1" operator="in" result="bent" />
        <feConvolveMatrix in="bent" order="3" kernelMatrix="1 2 1 2 4 2 1 2 1" divisor="16" edgeMode="duplicate" result="refracted" />
        <feFlood floodColor="rgb(128,128,128)" result="lightGround" />
        <feImage href={light} x={pad} y={pad} width={size} height={size} preserveAspectRatio="none" result="light0" />
        <feMerge result="light">
          <feMergeNode in="lightGround" />
          <feMergeNode in="light0" />
        </feMerge>
        <feComposite in="light" in2="refracted" operator="in" result="lightOn" />
        <feBlend mode="hard-light" in="lightOn" in2="refracted" />
      </filter>
    </svg>
  );
}
