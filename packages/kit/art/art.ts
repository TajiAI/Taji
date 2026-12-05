// The line drawing of the no-desk state: a few convex-polygon prisms with rounded corners or free strokes; three.js line
// segments on WebGPU, or its WebGL 2 backend; where neither starts the slot stays empty.
import {
  BufferGeometry,
  Color,
  ExtrudeGeometry,
  Group,
  Line2NodeMaterial,
  Mesh,
  MeshBasicNodeMaterial,
  NormalBlending,
  PerspectiveCamera,
  Scene,
  Shape,
  Vector2,
  Vector3,
  WebGPURenderer,
} from "three/webgpu";
import { LineSegments2 } from "three/addons/lines/webgpu/LineSegments2.js";
import { LineSegmentsGeometry } from "three/addons/lines/LineSegmentsGeometry.js";
import { animate, motionValue, type AnimationPlaybackControls } from "motion";
import { settle } from "../shell/motion";
import { colorOf } from "../chart/colorOf";
import { drawingBuffer, park } from "../chart/buffer";
import { directOutput } from "./output";

export type Art = { backend: "webgpu" | "webgl2"; parts: number; setLit(n: number, animate: boolean): void; dispose(): void };
type ArtTokens = { art: string; yours: string };

/** The tokens a drawing strokes with, as `el` computes them. */
export function artTokens(el: Element): ArtTokens {
  const style = getComputedStyle(el);
  const token = (name: string) => style.getPropertyValue(name).trim();
  return { art: token("--art"), yours: token("--yours") };
}

/** How much of the frame (NDC) the resting drawing spans, and the most the fully hovered one may reach. */
const REST = 0.9, HOVER = 0.97;
/** Degrees: narrow, so the drawing is near-isometric and a mirrored pair of parts projects mirrored. */
const FOV = 10;
const reduced = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

type Pt = [number, number];
type C3 = [number, number, number];
/* a part: a convex CCW outline in XZ about the solid's centre, height, centre (y up), corner radius */
type Solid = [Pt[], number, C3, number];
/* a polyline about its part's centre; `n` the outward normal of the surface each point lies on, absent when the
   part has no surface (such a stroke is always drawn solid) */
type Stroke = { pts: C3[]; n?: C3[] };
/* a sketch part: strokes on a surface, the surface its depth mesh (null: nothing hides behind it), centre */
type Sketch = { strokes: Stroke[]; surface: BufferGeometry | null; centre: C3 };
export type Part = Solid | Sketch;
const isSketch = (p: Part): p is Sketch => !Array.isArray(p);
const centreOf = (p: Part): C3 => (isSketch(p) ? p.centre : p[2]);
/** One drawing: its parts in lighting order, and how far each part moves at full hover. */
export type Drawing = { eid: string; parts: Part[]; hover: C3[] };
const rect = (w: number, d: number): Pt[] => [[w / 2, d / 2], [-w / 2, d / 2], [-w / 2, -d / 2], [w / 2, -d / 2]];
/** `p` with its centre offset by `d`. */
const moved = (p: Part, [dx, dy, dz]: C3): Part => {
  const [x, y, z] = centreOf(p), c: C3 = [x + dx, y + dy, z + dz];
  return isSketch(p) ? { ...p, centre: c } : [p[0], p[1], c, p[3]];
};
/** World units each part rests off its neighbours along its hover direction, so the cuts read before a hover. */
const GAP = 0.08;
function drawing(eid: string, parts: Part[], hover: C3[]): Drawing {
  return {
    eid,
    parts: parts.map((p, i) => { const [x, y, z] = hover[i]!, m = Math.hypot(x, y, z) || 1; return moved(p, [(x / m) * GAP, (y / m) * GAP, (z / m) * GAP]); }),
    hover,
  };
}
/** A board of the desk's top, one of two lying side by side along x. */
const board = (z: number): Solid => [rect(4, 0.8), 0.25, [0, 1.005, z], 0.08];
const post = (x: number): Solid => [rect(0.4, 1.6), 0.8, [x, 0.4, 0], 0.08];
export const DRAWINGS: { desk: Drawing } = {
  // a desk: its top split lengthwise into two boards on a post at each end; hovering slides the boards apart along
  // their length and drops the posts
  desk: drawing(
    "state.nodesk.art",
    [board(-0.44), board(0.44), post(-1.6), post(1.6)],
    [[-0.35, 0, 0], [0.35, 0, 0], [0, -0.25, 0], [0, -0.25, 0]],
  ),
};
/** A token's colour as the chart's for a canvas in Display-P3 (`p3`) or sRGB (`colorOf`), and its alpha. */
function tone(value: string, p3: boolean): { color: Color; a: number } {
  // Chrome computes a custom property's `rgb(r g b / a%)` as `#rrggbbaa`; another form's alpha follows its slash.
  const hex = /^#[0-9a-f]{8}$/i.test(value);
  const slash = /\/\s*([\d.]+)(%?)\s*\)$/.exec(value);
  const a = hex ? Number.parseInt(value.slice(7), 16) / 255 : slash ? Number(slash[1]) / (slash[2] ? 100 : 1) : 1;
  return { color: colorOf(hex ? value.slice(0, 7) : value, p3), a };
}
type Face = { n: Vector3; f: Vector3 };
type Edge3 = { a: C3; b: C3; faces: Face[] };
/* A convex polygon prism with rounded corners, centred on the origin: the depth-only mesh, and its edges each tagged with
   the faces it borders (top and bottom outlines: the cap and that segment's side; a vertical at each arc's midpoint: the
   corner's two flat sides). Corner k is an arc of radius r about the point r inside both of its edges. */
function prism(outline: Pt[], h: number, r: number): { geo: ExtrudeGeometry; edges: Edge3[] } {
  const n = outline.length, at = (k: number) => outline[(k + n) % n]!;
  // outward normal angle of edge k, from vertex k to k+1
  const normal = (k: number) => { const [px, pz] = at(k), [qx, qz] = at(k + 1); return Math.atan2(-(qx - px), qz - pz); };
  const arcs = outline.map(([px, pz], k) => {
    const a0 = normal(k - 1);
    let a1 = normal(k);
    while (a1 < a0) a1 += 2 * Math.PI;
    const n0 = [Math.cos(a0), Math.sin(a0)], n1 = [Math.cos(a1), Math.sin(a1)], s = r / (1 + n0[0]! * n1[0]! + n0[1]! * n1[1]!);
    return { cx: px - s * (n0[0]! + n1[0]!), cz: pz - s * (n0[1]! + n1[1]!), a0, a1 };
  });
  const rim = arcs.flatMap(({ cx, cz, a0, a1 }, k) => Array.from({ length: 7 }, (_, j) => {
    const a = a0 + ((a1 - a0) * j) / 6;
    return { x: cx + r * Math.cos(a), z: cz + r * Math.sin(a), a, k };
  }));
  const shape = new Shape(rim.map((p) => new Vector2(p.x, -p.z)));
  const geo = new ExtrudeGeometry(shape, { depth: h, bevelEnabled: false }).rotateX(-Math.PI / 2).translate(0, -h / 2, 0);
  const side = (a: number) => new Vector3(Math.cos(a), 0, Math.sin(a));
  const edges: Edge3[] = [];
  rim.forEach((p, i) => {
    const q = rim[(i + 1) % rim.length]!;
    // an arc segment's side normal is at its mid-angle; a straight segment's is its edge's, where the next arc starts
    const a = p.k === q.k ? (p.a + q.a) / 2 : q.a;
    for (const y of [h / 2, -h / 2]) {
      const mid = new Vector3((p.x + q.x) / 2, y, (p.z + q.z) / 2);
      edges.push({ a: [p.x, y, p.z], b: [q.x, y, q.z], faces: [{ n: new Vector3(0, Math.sign(y), 0), f: mid }, { n: side(a), f: mid }] });
    }
  });
  for (const { cx, cz, a0, a1 } of arcs) {
    const a = (a0 + a1) / 2, x = cx + r * Math.cos(a), z = cz + r * Math.sin(a), mid = new Vector3(x, 0, z);
    edges.push({ a: [x, -h / 2, z], b: [x, h / 2, z], faces: [{ n: side(a0), f: mid }, { n: side(a1), f: mid }] });
  }
  return { geo, edges };
}

/** `drawing`, appended to `slot` as line segments on the GPU; null, the slot left empty, where no backend starts or the
    slot has no size. */
export async function mountArt(slot: HTMLElement, tokens: ArtTokens, drawing: Drawing, forceWebGL = false): Promise<Art | null> {
  const canvas = document.createElement("canvas");
  canvas.className = "art";
  canvas.dataset.eid = drawing.eid;
  canvas.dataset.parts = String(drawing.parts.length);
  canvas.setAttribute("aria-hidden", "true");
  slot.append(canvas);
  const renderer = new WebGPURenderer({ canvas, alpha: true, antialias: true, forceWebGL });
  try {
    await renderer.init();
  } catch {
    renderer.dispose();
    canvas.remove();
    return null;
  }
  // a hidden slot: framing a zero-size canvas would never fit
  if (canvas.clientWidth === 0 || canvas.clientHeight === 0) {
    void renderer.dispose();
    canvas.remove();
    return null;
  }
  directOutput(renderer);
  const backend = (renderer.backend as { isWebGPUBackend?: boolean }).isWebGPUBackend ? "webgpu" : "webgl2";
  canvas.dataset.backend = backend;
  const space = drawingBuffer(renderer, canvas, matchMedia("(color-gamut: p3)").matches).colorSpace;
  canvas.dataset.colorSpace = space;
  renderer.setPixelRatio(devicePixelRatio);
  renderer.setSize(canvas.clientWidth, canvas.clientHeight, false);
  renderer.autoClear = false;
  const p3 = space === "display-p3";
  const rest = tone(tokens.art, p3), lit = tone(tokens.yours, p3);
  const n = drawing.parts.length;
  // a sketch's segment is an edge of one face, the surface at its midpoint
  const shapes = drawing.parts.map((p): { geo: BufferGeometry; edges: Edge3[] } => isSketch(p)
    ? {
      geo: p.surface ?? new BufferGeometry(),
      edges: p.strokes.flatMap(({ pts, n: ns }) => pts.slice(1).map((b, k): Edge3 => {
        const a = pts[k]!;
        if (!ns) return { a, b, faces: [] };
        const na = ns[k]!, nb = ns[k + 1]!;
        return { a, b, faces: [{ n: new Vector3(na[0] + nb[0], na[1] + nb[1], na[2] + nb[2]).normalize(), f: new Vector3((a[0] + b[0]) / 2, (a[1] + b[1]) / 2, (a[2] + b[2]) / 2) }] };
      })),
    }
    : prism(p[0], p[1], p[3]));
  const elev = (22 * Math.PI) / 180, az = Math.PI / 4, v = new Vector3();
  const eye = new Vector3(Math.cos(elev) * Math.sin(az), Math.sin(elev), Math.cos(elev) * Math.cos(az));
  const right = new Vector3(Math.cos(az), 0, -Math.sin(az)), screenUp = new Vector3().crossVectors(eye, right);
  // every drawn point of every part, at rest (0) or fully hovered (1): the rounded rims, which sit well inside a sharp corner
  const corners = (k: 0 | 1) =>
    drawing.parts.map(centreOf).flatMap((c, i) => shapes[i]!.edges.flatMap((e) => [e.a, e.b]).map(([x, y, z]): C3 =>
      [c[0] + x + k * drawing.hover[i]![0], c[1] + y + k * drawing.hover[i]![1], c[2] + z + k * drawing.hover[i]![2]]));
  const camera = new PerspectiveCamera(FOV, canvas.clientWidth / canvas.clientHeight, 0.1, 200);
  // Framed on the drawn points, not a bounding sphere, which would leave a flat plate far smaller: the camera backs off
  // until the resting drawing sits inside REST and the fully hovered one inside HOVER; the middle moves twice to the hovered drawing's projected middle, refitting after each, because a
  // world box's middle projects off-centre under perspective.
  const mid = new Vector3();
  const frame = (recentre: boolean) => {
    const poses = ([[0, REST], [1, HOVER]] as const).map(([k, fit]) => ({ fit, pts: corners(k).map((c) => new Vector3(...c).sub(mid)) }));
    const fits = (d: number) => {
      camera.position.copy(eye).multiplyScalar(d);
      camera.lookAt(0, 0, 0);
      camera.updateMatrixWorld();
      return poses.every(({ fit, pts }) => pts.every((p) => {
        v.copy(p).project(camera);
        return Math.abs(v.x) <= fit && Math.abs(v.y) <= fit;
      }));
    };
    // from outside the sphere, so no corner is ever behind the camera
    let d = 1.2 * Math.max(...poses[1]!.pts.map((p) => p.length()));
    while (!fits(d)) d *= 1.01;
    if (!recentre) return d;
    const ndc = poses[1]!.pts.map((p) => v.copy(p).project(camera).clone());
    const half = d * Math.tan((FOV * Math.PI) / 360), xs = ndc.map((p) => p.x), ys = ndc.map((p) => p.y);
    mid.addScaledVector(right, ((Math.min(...xs) + Math.max(...xs)) / 2) * half * camera.aspect).addScaledVector(screenUp, ((Math.min(...ys) + Math.max(...ys)) / 2) * half);
    return d;
  };
  frame(true);
  frame(true);
  const dist = frame(false);
  const centred = (c: C3): C3 => [c[0] - mid.x, c[1] - mid.y, c[2] - mid.z];
  // world units per CSS pixel at the origin, so a dash is 1 px and its gap 2
  const px = (2 * dist * Math.tan((FOV * Math.PI) / 360)) / canvas.clientHeight;
  const scene = new Scene(), group = new Group();
  scene.add(group);
  const depthOnly = () => new MeshBasicNodeMaterial({ colorWrite: false, polygonOffset: true, polygonOffsetFactor: 1, polygonOffsetUnits: 1 });
  // Widths are CSS px off the viewport, so a stroke is 1 CSS px at any devicePixelRatio. Normal blending
  // over the cleared, alpha canvas: the material's `transparent` path blends against an opaque pass this has not got.
  const stroke = (t: { color: Color; a: number }) => new Line2NodeMaterial({ color: t.color.clone(), opacity: t.a, linewidth: 1, worldUnits: false, blending: NormalBlending });
  const parts = drawing.parts.map((p, i) => {
    const centre = centred(centreOf(p));
    const { geo, edges } = shapes[i]!;
    const holder = new Group();
    holder.position.set(...centre);
    const depth = new Mesh(geo, depthOnly());
    const solid = stroke(rest);
    const dashed = new Line2NodeMaterial({ color: rest.color.clone(), opacity: rest.a / 2, linewidth: 1, worldUnits: false, blending: NormalBlending, dashed: true, dashSize: px, gapSize: 2 * px });
    const front = new LineSegments2(new LineSegmentsGeometry(), solid), back = new LineSegments2(new LineSegmentsGeometry(), dashed);
    front.renderOrder = back.renderOrder = 1;
    holder.add(depth, front, back);
    group.add(holder);
    return { i, centre, holder, depth, geo, edges, front, back, solid, dashed, sig: "", t: 0, from: 0, to: 0 };
  });
  type Drawn = (typeof parts)[number];
  const paint = (part: Drawn) => {
    part.solid.color.lerpColors(rest.color, lit.color, part.t);
    part.solid.opacity = rest.a + (lit.a - rest.a) * part.t;
    part.dashed.color.copy(part.solid.color);
    part.dashed.opacity = part.solid.opacity / 2;
  };
  const Y = new Vector3(0, 1, 0), nv = new Vector3(), fv = new Vector3();
  const facing = (part: Drawn, { n: n0, f: f0 }: Face) => nv.copy(n0).applyAxisAngle(Y, group.rotation.y)
    .dot(fv.copy(f0).add(part.holder.position).applyAxisAngle(Y, group.rotation.y).negate().add(camera.position)) > 0;
  const lines = (line: LineSegments2, positions: number[]) => {
    line.geometry.dispose();
    line.geometry = new LineSegmentsGeometry().setPositions(positions);
    line.computeLineDistances();
    line.userData.any = positions.length > 0;
  };
  const flat = (list: Edge3[]) => list.flatMap((e) => [...e.a, ...e.b]);
  // A part's own back edges are drawn dashed against every other part's depth, so only a nearer part hides them; then
  // every front edge against every part's depth.
  const draw = () => {
    for (const part of parts) {
      const hidden = part.edges.map((e) => e.faces.length > 0 && !e.faces.some((face) => facing(part, face)));
      const sig = hidden.map(Number).join("");
      if (sig !== part.sig) {
        part.sig = sig;
        lines(part.front, flat(part.edges.filter((_, k) => !hidden[k])));
        lines(part.back, flat(part.edges.filter((_, k) => hidden[k])));
      }
    }
    renderer.clear();
    parts.forEach((_, i) => {
      parts.forEach((o, j) => { o.depth.visible = j !== i; o.front.visible = false; o.back.visible = j === i && o.back.userData.any; });
      renderer.clearDepth();
      renderer.render(scene, camera);
    });
    for (const o of parts) { o.depth.visible = true; o.front.visible = o.front.userData.any; o.back.visible = false; }
    renderer.clearDepth();
    renderer.render(scene, camera);
    park(renderer);
  };

  const spread = motionValue(0);
  const place = () => {
    const s = spread.get();
    for (const part of parts) {
      const o = drawing.hover[part.i]!;
      part.holder.position.set(part.centre[0] + o[0] * s, part.centre[1] + o[1] * s, part.centre[2] + o[2] * s);
    }
    canvas.dataset.spread = s.toFixed(2);
  };
  const offSpread = spread.on("change", () => { place(); draw(); });
  const aim = (value: number) => {
    if (reduced()) return;
    animate(spread, value, settle);
  };
  const toward = (e: PointerEvent) => {
    if (e.pointerType === "touch") return;
    aim(Math.min(1, Math.max(0, 1 - e.offsetY / canvas.clientHeight)));
  };
  const away = (e: PointerEvent) => {
    if (e.pointerType === "touch") return;
    aim(0);
  };
  const listeners: [string, (e: PointerEvent) => void][] = [["pointermove", toward], ["pointerenter", toward], ["pointerleave", away]];
  for (const [type, fn] of listeners) canvas.addEventListener(type as "pointermove", fn);
  let turning: AnimationPlaybackControls[] = [];
  place();
  draw();
  return {
    backend,
    parts: n,
    setLit(count, smooth) {
      for (const a of turning) a.stop();
      turning = [];
      const was = canvas.dataset.lit;
      canvas.dataset.lit = String(count);
      parts.forEach((part, i) => { part.from = part.t; part.to = i < count ? 1 : 0; });
      if (!smooth || reduced() || was === String(count)) {
        parts.forEach((part) => { part.t = part.to; paint(part); });
        draw();
        return;
      }
      turning = [
        animate(0, 1, {
          duration: 0.15,
          ease: "linear",
          onUpdate: (c) => { parts.forEach((part) => { part.t = part.from + (part.to - part.from) * c; paint(part); }); draw(); },
        }),
      ];
    },
    dispose() {
      for (const a of turning) a.stop();
      spread.stop();
      offSpread();
      for (const [type, fn] of listeners) canvas.removeEventListener(type as "pointermove", fn);
      for (const part of parts) {
        part.geo.dispose();
        (part.depth.material as MeshBasicNodeMaterial).dispose();
        part.front.geometry.dispose();
        part.back.geometry.dispose();
        part.solid.dispose();
        part.dashed.dispose();
      }
      void renderer.dispose();
      canvas.remove();
    },
  };
}
