// Taji between the user's AI (left) and their providers (right), each a ring of marks turning in the other's sense. A
// request runs from an agent through Taji out to the providers facing it and merges back home; the pointer lenses a
// ring and zooms a mark.
// Drawn by WebGPURenderer in TSL, on its WebGL 2 backend where there is no WebGPU.
import {
  abs, attribute, clamp, cos, cross, dot, float, fract, instancedBufferAttribute, int, max, mix, modelViewMatrix, normalize,
  pow, select, sin, smoothstep, step, uniform, uniformArray, uv, varying, vec3, vec4,
} from "three/tsl";
import * as T from "three/webgpu";
import { colorOf } from "@taji/kit/chart/colorOf";
import { drawingBuffer, park } from "@taji/kit/chart/buffer";
import { directOutput } from "@taji/kit/art/output";
import { FACE } from "@taji/kit/shell/Mark";
import { AGENTS, PROVIDERS, type Mark } from "./marks";

type Side = -1 | 1;
type F = T.Node<"float">;
type V3 = T.Node<"vec3">;

const INK = "#ece6da", GOLD = "#C9A961", HOT = "#fff1d6";
const TAU = Math.PI * 2, deg = (d: number) => (d * Math.PI) / 180;
const ASSEMBLED = 3.5, DRAWN = 4.3;
// a request's timeline in seconds: in to Taji, choose, out to the providers, they ping, back to Taji, one merged pulse home;
// SLOW stretches each leg and the interval between requests alike, so the number in flight holds
const SLOW = 1.6, LEG = 0.7 * SLOW, IN = LEG, COMMIT = IN + 0.25, PING = COMMIT + LEG, BACK = PING + 0.1, HOME = BACK + LEG, DONE = HOME + LEG;
// requests in flight at most (one more while an agent is hovered), each with up to FAN comets; DRIPS: the ambient
// provider-to-Taji pulses in flight at most
const MAXREQ = 4, FAN = 5, DRIPS = 6, RIM = 0.2, FADE = 0.6, SIZE = 0.48, FORK = 0.6, REST = 0.2;
// each cluster is one evenly spaced ring turning a slot every SLOT s, AI and providers in opposite senses; a chip's facing
// weight is a raised cosine of its angle off the direction of Taji, zero past WINDOW; spacing keeps rims clear at any
// fisheye and hover scale. FISH is the focus's reach. Per side, indexed by ix(side): AI first
const SLOT = 4.5, FISH = 0.57, CENTRE = [-1.85, 2.05], REACH = [0.95, 1.2], RING = [0.62, 0.9];
const WINDOW = [deg(100), deg(95)], SENSE = [1, -1], TOWARD = [0, Math.PI];
// the world box the camera frames: both rings at full fisheye and hover
const HALF_W = 3.45, HALF_H = 1.45, FOV = 30;
// a mark's visible reach, its glyph box's half-diagonal, as a share of its chip
const LOGO = 0.3;
const ix = (side: Side) => (side + 1) >> 1;
const wrap = (a: number) => Math.atan2(Math.sin(a), Math.cos(a));
const weigh = (side: Side, off: number) => (Math.abs(off) < WINDOW[ix(side)]! ? 0.5 + 0.5 * Math.cos((Math.PI * off) / WINDOW[ix(side)]!) : 0);
const rim = (fs: number) => 0.46 * SIZE * fs;
const ease = (x: number) => (x <= 0 ? 0 : x >= 1 ? 1 : x * x * (3 - 2 * x));
const bell = (x: number, a: number, b: number, edge: number) => ease((x - a) / edge) * (1 - ease((x - (b - edge)) / edge));
const gauss = () => { let u = 0, v = 0; while (!u) u = Math.random(); while (!v) v = Math.random(); return Math.sqrt(-2 * Math.log(u)) * Math.cos(TAU * v); };
const pick = <V>(list: V[]) => list[Math.floor(Math.random() * list.length)]!;

// cubic Bézier and its derivative, on the GPU
const bez = (a: V3, b: V3, c: V3, d: V3, t: F) => {
  const s = float(1).sub(t);
  return a.mul(s.mul(s).mul(s)).add(b.mul(s.mul(s).mul(t).mul(3))).add(c.mul(s.mul(t).mul(t).mul(3))).add(d.mul(t.mul(t).mul(t)));
};
const dbez = (a: V3, b: V3, c: V3, d: V3, t: F) => {
  const s = float(1).sub(t);
  return b.sub(a).mul(s.mul(s).mul(3)).add(c.sub(b).mul(s.mul(t).mul(6))).add(d.sub(c).mul(t.mul(t).mul(3)));
};

/** The exchange, appended to `slot` and running until dispose(); an empty slot where neither WebGPU nor WebGL 2 starts. */
export function mountExchange(slot: HTMLElement, forceWebGL = false): { dispose(): void } {
  const host = document.createElement("div");
  host.className = "exchange";
  host.setAttribute("aria-hidden", "true");
  const canvas = document.createElement("canvas");
  const tag = document.createElement("span");
  tag.className = "exchange-tag";
  host.append(canvas, tag);
  slot.append(host);
  const renderer = new T.WebGPURenderer({ canvas, antialias: true, forceWebGL });
  const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
  // The colours are made before `init()` says what the context takes: they follow the screen's gamut, as the buffer asks.
  const p3 = matchMedia("(color-gamut: p3)").matches;
  const col = (hex: string, k = 1) => colorOf(hex, p3).multiplyScalar(k);
  renderer.setPixelRatio(devicePixelRatio);
  // The light is tuned to blend on sRGB-encoded values, as WebGLRenderer blends: a linear half-float target brightens
  // every faint additive glow. The clear is written unconverted, so it is given in encoded values.
  directOutput(renderer);
  renderer.setClearColor(new T.Color().setStyle(getComputedStyle(slot).getPropertyValue("--ground").trim(), T.LinearSRGBColorSpace), 1);
  const scene = new T.Scene(), camera = new T.PerspectiveCamera(FOV, 1, 0.05, 200);
  const uFocus = uniform(8), uDepth = uniform(3), uTime = uniform(0);
  const pointer = { x: 0, y: 0, ndc: new T.Vector2(9, 9), inside: false };
  let width = 1, height = 1, time = 0, alive = true, ready = false;
  const offs: (() => void)[] = [];
  const on = <K extends keyof DocumentEventMap>(target: HTMLElement | Document, type: K, fn: (e: DocumentEventMap[K]) => void) => {
    target.addEventListener(type, fn as EventListener);
    offs.push(() => target.removeEventListener(type, fn as EventListener));
  };
  const project = (v: T.Vector3) => { const p = v.clone().project(camera); return { x: ((p.x + 1) / 2) * width, y: ((1 - p.y) / 2) * height }; };

  const canvas2d = (n: number) => { const c = document.createElement("canvas"); c.width = c.height = n; return [c, c.getContext("2d")!] as const; };
  const textures = new Set<T.Texture>();
  const texture = (c: HTMLCanvasElement) => {
    const t = new T.CanvasTexture(c);
    t.colorSpace = T.SRGBColorSpace;
    textures.add(t);
    return t;
  };
  const glow = (() => {
    const N = 128, [c, g] = canvas2d(N), r = g.createRadialGradient(N / 2, N / 2, 0, N / 2, N / 2, N / 2);
    r.addColorStop(0, "rgba(255,255,255,1)"); r.addColorStop(0.2, "rgba(255,255,255,0.55)"); r.addColorStop(0.5, "rgba(255,255,255,0.12)"); r.addColorStop(1, "rgba(255,255,255,0)");
    g.fillStyle = r; g.fillRect(0, 0, N, N);
    return texture(c);
  })();
  // a chip: its mark alone in cream, or an image file drawn in its own colours once it loads
  const chipTexture = (mark: Mark) => {
    const N = 256, [c, g] = canvas2d(N), m = N / 2, t = texture(c);
    if (mark.src) {
      const img = new Image();
      img.onload = () => {
        if (!alive) return;
        const k = (N * 0.42 * (mark.optical ?? 1)) / Math.max(img.naturalWidth, img.naturalHeight), w = img.naturalWidth * k, h = img.naturalHeight * k;
        g.drawImage(img, m - w / 2, m - h / 2, w, h);
        t.needsUpdate = true;
        invalidate();
      };
      img.src = mark.src;
      return t;
    }
    const [x, y, w, h] = mark.box!, s = (N * 0.42 * (mark.optical ?? 1)) / Math.max(w, h);
    g.fillStyle = INK;
    g.translate(m - (x + w / 2) * s, m - (y + h / 2) * s);
    g.scale(s, s);
    g.fill(new Path2D(mark.d), mark.evenodd ? "evenodd" : "nonzero");
    return t;
  };
  const sprite = (map: T.Texture, color: T.Color, size: number, opts: { blending?: T.Blending; opacity?: number } = {}) => {
    const s = new T.Sprite(new T.SpriteNodeMaterial({ map, color, transparent: true, depthWrite: false, depthTest: false, ...opts }));
    s.scale.setScalar(size);
    return s;
  };
  // n instanced flat discs at p (local to `sys`), `size` 1/45 of a CSS px each, dimmed with view depth past uFocus
  const dots = (n: number, p: V3, size: F, color: V3, alpha: F, renderOrder: number) => {
    const mat = new T.PointsNodeMaterial({ transparent: true, depthWrite: false, depthTest: false, blending: T.AdditiveBlending });
    mat.sizeAttenuation = false;
    mat.positionNode = p;
    mat.sizeNode = select(alpha.lessThan(0.002), float(0), max(float(1), size.mul(45)));
    const vz = modelViewMatrix.mul(vec4(p, 1)).z.negate();
    const vC = varying(vec4(color, alpha.mul(mix(float(1), float(0.45), smoothstep(uFocus.sub(uDepth), uFocus.add(uDepth), vz)))));
    const q = uv().sub(0.5);
    mat.colorNode = vec4(vC.rgb, vC.a.mul(step(dot(q, q), 0.25)));
    const s = new T.Sprite(mat);
    s.count = n;
    s.frustumCulled = false;
    s.renderOrder = renderOrder;
    return s;
  };
  const instanced = <K extends "float" | "vec3" | "vec4">(arr: Float32Array, k: number) => instancedBufferAttribute<K>(new T.InstancedBufferAttribute(arr, k));
  const floats = (n: number, v: number) => uniformArray<"float">(new Array(n).fill(v) as number[], "float");

  const sys = new T.Group();
  scene.add(sys);
  // the core: the gold mark over a soft gold halo, which flares while a request passes
  const core = (() => {
    const size = 0.55, add = { blending: T.AdditiveBlending };
    const halo = sprite(glow, col(GOLD), size * 3.2, { ...add, opacity: 0.22 }), halo2 = sprite(glow, col(GOLD), size * 1.5, { ...add, opacity: 0.18 });
    // `Mark`'s drawing (kit): the ring, then the cat inside it, in a 512 box
    const N = 512, [c, g] = canvas2d(N);
    g.strokeStyle = "#fff"; g.fillStyle = "#fff"; g.lineWidth = 28;
    g.beginPath(); g.arc(256, 256, 223, 0, TAU); g.stroke();
    g.translate(256, 256); g.scale(0.9415, 0.9415); g.translate(-256, -256);
    g.beginPath(); g.arc(256, 256, 205, 0, TAU); g.clip(); g.fill(new Path2D(FACE), "evenodd");
    const mark = sprite(texture(c), col(GOLD), size * 0.5);
    mark.renderOrder = 6;
    sys.add(halo, halo2, mark);
    return (k: number, t: number) => { halo.material.opacity = 0.2 + 0.25 * k + 0.03 * Math.sin(t * 1.3); halo2.material.opacity = 0.16 + 0.3 * k; };
  })();

  type Chip = ReturnType<typeof mk>;
  const mk = (name: string, mark: Mark, group: "ai" | "data" | "broker", side: Side, k: number, i: number) => {
    const halo = sprite(glow, col(GOLD), SIZE * 1.9, { blending: T.AdditiveBlending, opacity: 0 }), s = sprite(chipTexture(mark), col("#ffffff"), SIZE);
    halo.renderOrder = 3; s.renderOrder = 4;
    sys.add(halo, s);
    const scatter = new T.Vector3((Math.random() * 2 - 1) * 3.2, (Math.random() * 2 - 1) * 2, (Math.random() * 2 - 1) * 1.5);
    return { name, group, side, k, s, halo, scatter, delay: 0.15 + i * (2.0 / (AGENTS.length + PROVIDERS.length)), lit: 0, on: 0, vis: 1, fs: 1, hov: 0, angle: 0, facing: 1, home: new T.Vector2(), seat: new T.Vector3(), world: new T.Vector3() };
  };
  const agents = AGENTS.map(([name, mark], k) => mk(name, mark, "ai", -1, k, k));
  const providers = PROVIDERS.map(([name, mark, group], k) => mk(name, mark, group, 1, k, AGENTS.length + k));
  const chips = [...agents, ...providers];
  const reel = threads(chips.length);
  sys.add(reel.object);

  // one route per chip, from the fork out to the chip, and a trunk a side from Taji's rim to the fork, lines n and n + 1
  type Route = { P: T.Vector3[]; lit: number; gold: number; rev: number; flick: number; flickAmt: number; flickGold: number; c: Chip | null };
  const route = (c: Chip | null): Route => ({ P: [0, 1, 2, 3].map(() => new T.Vector3()), lit: 0, gold: 0, rev: 0, flick: -9, flickAmt: 0, flickGold: 0, c });
  const edges = chips.map(route);
  const trunks = ([-1, 1] as const).map((side) => { const r = route(null); r.P[0]!.set(side * RIM, 0, 0); r.P[3]!.set(side * FORK, 0, 0); r.P[1]!.lerpVectors(r.P[0]!, r.P[3]!, 1 / 3); r.P[2]!.lerpVectors(r.P[0]!, r.P[3]!, 2 / 3); return r; });
  const lines = hairlines(edges.length + trunks.length);
  sys.add(lines.object);
  // motes strewn over each cluster's disc
  const motes = ([-1, 1] as const).flatMap((side) => Array.from({ length: 140 }, () => { const th = Math.random() * TAU, r = REACH[ix(side)]! * Math.sqrt(Math.random()); return [CENTRE[ix(side)]! + Math.cos(th) * r, Math.sin(th) * r, 0] as const; }));
  sys.add(haze(motes));
  const burst = shimmer();
  sys.add(burst.object);
  for (const side of [-1, 1] as const) {
    const h = sprite(glow, col(INK), side < 0 ? 2.6 : 3.2, { blending: T.AdditiveBlending, opacity: 0.05 });
    h.position.set(CENTRE[ix(side)]!, 0, 0);
    h.renderOrder = 0;
    sys.add(h);
  }
  const S = {
    data: streams(MAXREQ * FAN, 200, 0.022, 0.035), order: streams(MAXREQ * FAN, 200, 0.022, 0.035), drip: streams(DRIPS, 100, 0.018, 0.025),
    // a hovered chip's pulse to Taji
    ping: streams(1, 100, 0.022, 0.03),
  };
  S.order.u.uColor.value = col(GOLD);
  S.order.u.uHot.value = col(GOLD, 1.3);
  sys.add(S.data.object, S.order.object, S.drip.object, S.ping.object);

  // each side's focus springs to the pointer inside its cluster, else drifts chip to chip; size and opacity fall off from
  // it, and a hovered chip zooms
  const focus = ([-1, 1] as const).map((side) => ({ side, x: 0, y: 0, vx: 0, vy: 0, idle: 0, at: 0, lens: false }));
  const pointerAt = new T.Vector3(), plane = new T.Plane(new T.Vector3(0, 0, 1), 0), ray = new T.Raycaster();
  const onPlane = () => { if (!pointer.inside) return false; ray.setFromCamera(pointer.ndc, camera); return !!ray.ray.intersectPlane(plane, pointerAt); };
  const spin = (side: Side) => (SENSE[ix(side)]! * TAU) / ((side < 0 ? agents : providers).length * SLOT);
  // a chip's angle off the facing direction `ahead` s from now, signed so the turn carries it from negative to positive
  const offset = (c: Chip, ahead = 0) => SENSE[ix(c.side)]! * wrap(c.angle + spin(c.side) * ahead - TOWARD[ix(c.side)]!);
  function honeycomb(t: number, dt: number, hovered: Chip | null) {
    const over = !reduced && onPlane();
    for (const F of focus) {
      const g = F.side < 0 ? agents : providers, s = ix(F.side), c0 = CENTRE[s]!;
      g.forEach((c) => {
        c.angle = TOWARD[s]! + (c.k / g.length) * TAU + 0.5 * (TAU / g.length) * s + spin(F.side) * t;
        c.home.set(Math.cos(c.angle) * RING[s]!, Math.sin(c.angle) * RING[s]!);
        c.facing = weigh(F.side, offset(c));
      });
      if (t >= F.at) { F.idle = (F.idle + 1 + Math.floor(Math.random() * (g.length - 1))) % g.length; F.at = t + 2.5 + Math.random() * 1.5; }
      const lx = over ? pointerAt.x - c0 : 0, ly = over ? pointerAt.y : 0, d = Math.hypot(lx, ly);
      F.lens = over && d < REACH[s]! + 0.2;
      const tx = reduced ? 0 : F.lens ? lx * Math.min(1, REACH[s]! / d) : g[F.idle]!.home.x, ty = reduced ? 0 : F.lens ? ly * Math.min(1, REACH[s]! / d) : g[F.idle]!.home.y;
      // a stiff spring under the pointer, a slow drift when idle
      const w = F.lens ? 14 : 2.2, h = Math.min(dt, 0.05);
      if (reduced) Object.assign(F, { x: tx, y: ty, vx: 0, vy: 0 });
      else for (let k = 0; k < 4; k++) {
        F.vx += ((w * w * (tx - F.x) - 2 * w * F.vx) * h) / 4; F.vy += ((w * w * (ty - F.y) - 2 * w * F.vy) * h) / 4;
        F.x += (F.vx * h) / 4; F.y += (F.vy * h) / 4;
      }
      g.forEach((c) => {
        const k = Math.exp(-(((c.home.x - F.x) ** 2 + (c.home.y - F.y) ** 2) / (FISH * FISH)));
        c.hov = reduced ? +(c === hovered) : c.hov + (+(c === hovered) - c.hov) * Math.min(1, dt * 10);
        c.fs = 0.6 + k + (1.9 - 0.6 - k) * c.hov;
        c.vis = 0.5 + 0.5 * Math.max(k, c.hov);
        c.seat.set(c0 + c.home.x, c.home.y, 0);
      });
    }
  }
  // the chip under the pointer: the nearest whose rim holds it
  const underPointer = () => {
    if (!onPlane()) return -1;
    let best = -1, bd = 1;
    chips.forEach((c, i) => { const d = Math.hypot(pointerAt.x - c.s.position.x, pointerAt.y - c.s.position.y) / rim(c.fs); if (d < bd) { bd = d; best = i; } });
    return best;
  };
  // a branch from the fork to a facing chip's mark, wherever it is now: it leaves the fork turned off the axis and comes
  // into the mark from outside the ring, so it clears the chips nearer the facing point
  const branch = (P: T.Vector3[], c: Chip) => {
    const p = c.s.position, fx = c.side * FORK, L = Math.hypot(p.x - fx, p.y), r = LOGO * SIZE * c.fs * 1.15;
    const nx = Math.cos(c.angle), ny = Math.sin(c.angle), a = Math.sign(p.y) * 0.3, ux = (p.x - fx) / L, uy = p.y / L;
    P[0]!.set(fx, 0, 0);
    P[3]!.set(p.x + nx * r, p.y + ny * r, 0);
    P[1]!.set(fx + ((ux * Math.cos(a) - uy * Math.sin(a) * c.side) * L) / 3, ((uy * Math.cos(a) + ux * Math.sin(a) * c.side) * L) / 3, 0);
    P[2]!.set(P[3]!.x + (nx * L) / 3, P[3]!.y + (ny * L) / 3, 0);
  };

  // the exchange: a request leaves an agent, Taji fans data out to the facing providers (an order to one brokerage), and
  // merges the replies home
  type Request = { slot: number; kind: "data" | "order"; t0: number; ai: Route; cands: Route[]; targets: Route[] };
  const active: Request[] = [], drips: { slot: number; t0: number; e: Route }[] = [];
  let nextAt = 0, dripAt = 0, hoverAI = -1, tajiWas = false, hoverChip: Chip | null = null, ping: { t0: number; e: Route } | null = null;
  const shuffled = <V>(arr: V[]) => arr.map((x) => [Math.random(), x] as const).sort((a, b) => a[0] - b[0]).map(([, x]) => x);
  const edgeOf = (c: Chip) => edges[chips.indexOf(c)]!;
  // only a chip well inside the facing window now and still in it `ahead` s from now, so it stays wired for the whole
  // pulse: one entering or centred, never one leaving
  const avail = (list: Chip[], ahead = 0) => list.filter((c) => c.facing >= 0.5 && weigh(c.side, offset(c, ahead)) > 0);
  // false when no agent or provider can take part now
  const spawn = (t: number) => {
    const slot = [...Array(MAXREQ).keys()].find((k) => !active.some((r) => r.slot === k))!, ag = avail(agents, DONE);
    // a hovered agent is weighted 2 of 6, and the interval runs at 5/6, so its own rate doubles and the others' holds
    const pool = hoverAI >= 0 && ag.includes(agents[hoverAI]!) ? [...ag, agents[hoverAI]!] : ag;
    const brokers = avail(providers.filter((c) => c.group === "broker"), HOME);
    const kind = Math.random() < 0.25 && brokers.length ? "order" : "data";
    const ok = shuffled(kind === "data" ? avail(providers, HOME) : brokers);
    if (!pool.length || !ok.length) return false;
    const cands = ok.slice(0, kind === "data" ? 3 : ok.length).map(edgeOf);
    const targets = kind === "data" ? cands : [pick(cands)];
    active.push({ slot, kind, t0: t, ai: edgeOf(pick(pool)), cands, targets });
    // the providers' idle focus may jump to one the request lights
    if (Math.random() < 0.35) Object.assign(focus[1]!, { idle: targets[0]!.c!.k, at: time + 3 });
    return true;
  };
  // a comet along a route at x of its leg, lighting the route to `level`: it runs the trunk, then the branch, each taking
  // its share of x by chord length
  const leg = (s: Stream, k: number, e: Route, x: number, inward: boolean, level = 1) => {
    const parts = [trunks[ix(e.c!.side)]!, e], lens = parts.map((r) => r.P[0]!.distanceTo(r.P[3]!));
    let at = (inward ? 1 - x : x) * (lens[0]! + lens[1]!), j = 0;
    if (at > lens[0]!) { at -= lens[0]!; j = 1; }
    const lit = parts[j]!, P = lit.P, h = inward ? 1 - Math.min(1, at / (lens[j] || 1)) : Math.min(1, at / (lens[j] || 1));
    if (inward) s.set(k, P[3]!, P[2]!, P[1]!, P[0]!); else s.set(k, P[0]!, P[1]!, P[2]!, P[3]!);
    s.heads[k] = 1.3 * ease(h);
    s.lights[k] = level;
    // a faint data pulse only colours a route nothing brighter holds
    if (lit.lit <= level) { lit.lit = level; if (level < 1) lit.gold = 0; }
  };

  const O = new T.Vector3();
  const frame = (t: number, dt: number) => {
    const since = reduced ? 99 : t;
    honeycomb(t, dt, hoverChip);
    chips.forEach((c, i) => {
      // the assembly: a thread reaches out from the core and reels the chip into its seat
      const g = ease((since - c.delay) / 0.5), m = ease((since - c.delay - 0.45) / 1.1);
      c.s.position.lerpVectors(c.scatter, c.seat, m);
      c.halo.position.copy(c.s.position);
      reel.set(i, c.s.position, 0.5 * (1 - m) + 0.06, g * c.vis, g * c.vis * (1 - ease((since - c.delay - 1.6) / 0.8)));
    });
    sys.updateMatrixWorld(true);
    edges.forEach((e) => branch(e.P, e.c!));
    const drawn = reduced ? 1 : ease((since - ASSEMBLED) / (DRAWN - ASSEMBLED));

    for (const s of Object.values(S)) for (let k = 0; k < s.max; k++) { s.lights[k] = 0; s.heads[k] = -2; }
    for (const e of [...edges, ...trunks]) e.lit = Math.max(0, e.lit - dt / FADE);
    chips.forEach((c) => { c.on = 0; });
    let flare = 0;
    if (reduced) {
      // the still frame: one data request, from a facing agent fanned out to the facing providers
      [...avail(agents).slice(0, 1), ...avail(providers)].forEach((c, k) => {
        const e = edgeOf(c), tr = trunks[ix(c.side)]!;
        e.lit = 1; e.gold = 0; c.on = 1; tr.lit = 1;
        S.data.set(k, e.P[0]!, e.P[1]!, e.P[2]!, e.P[3]!); S.data.heads[k] = -1; S.data.lights[k] = 0.7;
      });
      flare = 0.3;
    } else if (since >= DRAWN) {
      const x = t - DRAWN;
      if (x >= nextAt) {
        if (active.length < (hoverAI >= 0 ? MAXREQ : MAXREQ - 1) && spawn(x)) nextAt = x + (0.8 + Math.random() * 0.7) * SLOW * (hoverAI >= 0 ? 5 / 6 : 1);
        else nextAt = x + 0.15;
      }
      // Taji is always listening: a faint data pulse from a facing provider every 0.3–0.6 s
      if (x >= dripAt) {
        const slot = [...Array(DRIPS).keys()].find((k) => !drips.some((d) => d.slot === k)), v = avail(providers, LEG);
        if (slot !== undefined && v.length) drips.push({ slot, t0: x, e: edgeOf(pick(v)) });
        dripAt = x + 0.3 + Math.random() * 0.3;
      }
      if (ping) { const a = (t - ping.t0) / LEG; if (a >= 1) ping = null; else leg(S.ping, 0, ping.e, a, true); }
      for (let n = drips.length - 1; n >= 0; n--) {
        const d = drips[n]!, a = (x - d.t0) / LEG;
        if (a >= 1) drips.splice(n, 1); else leg(S.drip, d.slot, d.e, a, true, 0.45);
      }
      for (let n = active.length - 1; n >= 0; n--) {
        const r = active[n]!, a = x - r.t0, s = S[r.kind], k0 = r.slot * FAN;
        if (a >= DONE) { active.splice(n, 1); continue; }
        const gold = +(r.kind === "order");
        r.ai.c!.on = 1;
        if (a < IN) leg(s, k0, r.ai, a / LEG, true);
        else if (a < COMMIT) r.cands.forEach((e, j) => { e.flickAmt = Math.max(e.flickAmt, 0.18 + 0.12 * Math.sin(a * 80 + j * 2)); e.flickGold = gold; });
        else if (a < PING) r.targets.forEach((e, j) => leg(s, k0 + j, e, (a - COMMIT) / LEG, false));
        else if (a >= BACK && a < HOME) r.targets.forEach((e, j) => leg(s, k0 + j, e, (a - BACK) / LEG, true));
        else if (a >= HOME) leg(s, k0, r.ai, (a - HOME) / LEG, false);
        if (a >= COMMIT) r.targets.forEach((e) => { e.gold = gold; });
        if (a < IN || a >= HOME) r.ai.gold = gold;
        trunks.forEach((tr) => { if (tr.lit === 1) tr.gold = gold; });
        r.targets.forEach((e) => { e.c!.on = Math.max(e.c!.on, bell(a, PING - 0.05, PING + 0.55, 0.12)); });
        flare = Math.max(flare, bell(a, IN - 0.1, COMMIT + 0.3, 0.15), 0.7 * bell(a, HOME - 0.1, HOME + 0.3, 0.12));
      }
    }

    // pointer: a chip shows its name and sheds a burst off its rim; a facing one also lights its branch and trunk and sends
    // a pulse to Taji; an agent asks more often; Taji checks every provider route once
    chips.forEach((c) => c.s.getWorldPosition(c.world));
    sys.getWorldPosition(O);
    const under = drawn >= 1 ? underPointer() : -1, o = project(O);
    const named = under >= 0 ? under : drawn >= 1 && pointer.inside && Math.hypot(o.x - pointer.x, o.y - pointer.y) < 28 ? chips.length : -1;
    const hovered = named >= 0 && named < chips.length ? chips[named]! : null;
    const was = hoverChip;
    hoverChip = hovered;
    if (hovered && !reduced) {
      const e = edges[named]!, tr = trunks[ix(hovered.side)]!, wired = hovered.facing >= 0.5;
      if (wired) for (const r of [e, tr]) if (r.lit < 0.85) { r.lit = 0.85; r.gold = 0; }
      if (hovered !== was) { if (wired) ping = { t0: t, e }; burst.start(t); }
      burst.at(hovered.s.position, rim(hovered.fs));
    }
    burst.amount(hovered && !reduced ? 1 : 0, dt);
    hoverAI = hovered && hovered.side < 0 ? named : -1;
    const taji = named === chips.length;
    if (taji && !tajiWas && !reduced) providers.forEach((_, j) => { edges[agents.length + j]!.flick = t + j * 0.05; });
    tajiWas = taji;

    chips.forEach((c) => {
      c.lit += (c.on - c.lit) * (reduced ? 1 : Math.min(1, dt * 8));
      const born = ease((since - c.delay) / 0.4);
      c.s.material.opacity = (0.4 + 0.45 * born + 0.15 * c.lit) * c.vis;
      c.s.scale.setScalar(SIZE * c.fs * (0.75 + 0.25 * born) * (1 + 0.12 * c.lit));
      c.halo.scale.setScalar(SIZE * 1.9 * c.fs);
      c.halo.material.opacity = c.lit * c.vis * 0.28;
    });
    // a branch is drawn faintly at rest to a facing chip and holds most of its light lit; a lit route draws on from Taji's
    // side and fades after
    const show = (e: Route, i: number, l: number, g: number, base: number) => {
      e.rev = reduced || base > 0.001 ? 1 : l > 0.01 ? Math.min(1, e.rev + dt / 0.3) : 0;
      lines.set(i, e.P, l, g, base, e.rev);
    };
    edges.forEach((e, i) => {
      const c = e.c!, check = reduced ? 0 : 0.55 * bell(t - e.flick, 0, 0.24, 0.06), fl = Math.max(e.flickAmt, check);
      show(e, i, Math.max(e.lit, fl) * (0.5 + 0.5 * c.vis) * c.facing, e.lit >= fl ? e.gold : e.flickAmt > check ? e.flickGold : 0, REST * 0.6 * c.vis * c.facing);
      e.flickAmt = 0;
    });
    trunks.forEach((tr, j) => show(tr, edges.length + j, tr.lit, tr.gold, REST));
    lines.u.uReveal.value = drawn;
    core(0.5 * flare, t);

    canvas.style.cursor = named >= 0 ? "pointer" : "default";
    // the tag clears the chip's rim, however far it has zoomed
    const dy = hovered ? Math.abs(project(hovered.world).y - project(hovered.world.clone().setY(hovered.world.y + rim(hovered.fs))).y) + 10 : 34;
    showTag(hovered ? hovered.name : "", hovered ? hovered.world : O, Math.max(34, dy));
  };

  // the tag sits below its point, above it at the bottom edge, and never past the slot's sides
  const showTag = (text: string, world: T.Vector3, dy: number) => {
    tag.classList.toggle("on", !!text);
    if (!text) return;
    tag.textContent = text;
    const s = project(world), w = tag.offsetWidth, h = tag.offsetHeight, pad = 6;
    const x = Math.min(Math.max(s.x - w / 2, pad), width - w - pad);
    const y = s.y + dy + h + pad > height ? s.y - dy - h : s.y + dy;
    tag.style.transform = `translate(${x}px, ${Math.max(pad, y)}px)`;
  };

  /* Streams of particles along cubic Béziers, one set of control points per stream, written each frame; the particles
     are placed on the GPU. head < 0: a steady flow; head in [0, 1]: a comet at that point. */
  type Stream = ReturnType<typeof streams>;
  function streams(max: number, perStream: number, size: number, spread: number) {
    const n = max * perStream, sid = new Float32Array(n), r = new Float32Array(n * 4);
    for (let i = 0; i < n; i++) { sid[i] = Math.floor(i / perStream); r.set([Math.random(), gauss() * 0.5, gauss() * 0.5, Math.random()], i * 4); }
    const P = Array.from({ length: max * 4 }, () => new T.Vector3());
    const lights: number[] = new Array(max).fill(0), heads: number[] = new Array(max).fill(-1);
    const su = {
      uP: uniformArray<"vec3">(P, "vec3"), uI: uniformArray<"float">(lights, "float"), uHead: uniformArray<"float">(heads, "float"), uSpeed: floats(max, 0.4), uSpread: floats(max, spread),
      uColor: uniform(col(INK)), uHot: uniform(col(HOT, 1.2)), uSize: uniform(size),
    };
    const aR = instanced<"vec4">(r, 4), i = int(instanced<"float">(sid, 1).add(0.5));
    const at = (j: number) => su.uP.element(i.mul(4).add(j)), a = at(0), b = at(1), c = at(2), d = at(3);
    // head < 0: a steady flow; else a comet whose tail trails behind it
    const head = su.uHead.element(i), flow = head.lessThan(0);
    const uf = fract(aR.x.add(uTime.mul(su.uSpeed.element(i)).mul(aR.w.mul(0.4).add(0.8))));
    const uc = head.sub(pow(aR.x, 1.6).mul(0.32));
    const w = select(flow, smoothstep(0, 0.1, uf).mul(smoothstep(1, 0.82, uf)), step(0, uc).mul(step(uc, 1)).mul(pow(float(1).sub(aR.x), 2)));
    const hot = select(flow, float(0), pow(float(1).sub(aR.x), 14));
    const sp = select(flow, sin(uf.mul(3.14159)).mul(aR.w.add(0.35)), aR.x.mul(1.4).add(0.15));
    const u = clamp(select(flow, uf, uc), 0, 1);
    const tg = normalize(dbez(a, b, c, d, u).add(1e-5));
    const n1 = normalize(cross(tg, select(abs(tg.y).greaterThan(0.9), vec3(1, 0, 0), vec3(0, 1, 0)))), n2 = cross(tg, n1);
    const p = bez(a, b, c, d, u).add(n1.mul(aR.y).add(n2.mul(aR.z)).mul(su.uSpread.element(i)).mul(sp));
    const object = dots(n, p, su.uSize.mul(hot.mul(1.2).add(1)).mul(aR.w.mul(0.8).add(0.6)), mix(su.uColor, su.uHot, hot), su.uI.element(i).mul(w).mul(hot.mul(1.5).add(0.5)), 1);
    return {
      object, u: su, max, heads, lights,
      set(i: number, a: T.Vector3, b: T.Vector3, c: T.Vector3, d: T.Vector3) { P[i * 4]!.copy(a); P[i * 4 + 1]!.copy(b); P[i * 4 + 2]!.copy(c); P[i * 4 + 3]!.copy(d); },
    };
  }

  /* The assembly's threads: a curve from the core to each chip, grown and faded per chip */
  function threads(count: number) {
    const SEG = 40, pos = new Float32Array(count * SEG * 6), uA = new Float32Array(count * SEG * 2), id = new Float32Array(count * SEG * 2);
    for (let c = 0; c < count; c++) for (let j = 0; j < SEG; j++) { const k = (c * SEG + j) * 2; uA[k] = j / SEG; uA[k + 1] = (j + 1) / SEG; id[k] = id[k + 1] = c; }
    const geo = new T.BufferGeometry();
    geo.setAttribute("position", new T.BufferAttribute(pos, 3).setUsage(T.DynamicDrawUsage));
    geo.setAttribute("aU", new T.BufferAttribute(uA, 1));
    geo.setAttribute("aId", new T.BufferAttribute(id, 1));
    const grow: number[] = new Array(count).fill(0), tone: number[] = new Array(count).fill(0);
    const u = attribute<"float">("aU", "float"), i = int(attribute<"float">("aId", "float").add(0.5));
    const uGrow = uniformArray<"float">(grow, "float"), uTone = uniformArray<"float">(tone, "float"), uCol = uniform(col(INK));
    const mat = new T.LineBasicNodeMaterial({ transparent: true, depthWrite: false, depthTest: false, blending: T.AdditiveBlending });
    mat.colorNode = vec4(uCol, varying(step(u, uGrow.element(i)).mul(uTone.element(i)).mul(u.mul(0.6).add(0.4))));
    const object = new T.LineSegments(geo, mat);
    object.frustumCulled = false;
    return {
      object,
      set(i: number, end: T.Vector3, lift: number, g: number, t: number) {
        grow[i] = g; tone[i] = t;
        let px = 0, py = 0, pz = 0;
        const mx = end.x * 0.5, my = end.y * 0.5 + lift, mz = end.z * 0.5;
        for (let j = 1; j <= SEG; j++) {
          const v = j / SEG, b = 2 * v * (1 - v), d = v * v, o = (i * SEG + j - 1) * 6;
          const x = b * mx + d * end.x, y = b * my + d * end.y, z = b * mz + d * end.z;
          pos[o] = px; pos[o + 1] = py; pos[o + 2] = pz;
          pos[o + 3] = px = x; pos[o + 4] = py = y; pos[o + 5] = pz = z;
        }
        geo.attributes.position!.needsUpdate = true;
      },
    };
  }

  /* The routes: a cubic each, drawn on from Taji's side; at rest at `base` ink, lit (0..1) brings it to full ink in its
     request's colour; rev (0..1) is how far it has drawn on */
  function hairlines(count: number) {
    const SEG = 48, pos = new Float32Array(count * SEG * 6), aU = new Float32Array(count * SEG * 2), id = new Float32Array(count * SEG * 2);
    for (let c = 0; c < count; c++) for (let j = 0; j < SEG; j++) { const k = (c * SEG + j) * 2; aU[k] = j / SEG; aU[k + 1] = (j + 1) / SEG; id[k] = id[k + 1] = c; }
    const geo = new T.BufferGeometry();
    geo.setAttribute("position", new T.BufferAttribute(pos, 3).setUsage(T.DynamicDrawUsage));
    geo.setAttribute("aU", new T.BufferAttribute(aU, 1));
    geo.setAttribute("aId", new T.BufferAttribute(id, 1));
    const fill = () => new Array(count).fill(0) as number[];
    const lit = fill(), gold = fill(), base = fill(), rev = fill();
    const hu = { uReveal: uniform(0), uCol: uniform(col(INK)), uData: uniform(col(INK)), uOrder: uniform(col(GOLD, 1.1)) };
    const u = attribute<"float">("aU", "float"), i = int(attribute<"float">("aId", "float").add(0.5));
    const at = (arr: number[]) => uniformArray<"float">(arr, "float").element(i);
    const l = at(lit), b = at(base);
    const mat = new T.LineBasicNodeMaterial({ transparent: true, depthWrite: false, depthTest: false, blending: T.AdditiveBlending });
    mat.colorNode = varying(vec4(
      mix(hu.uCol, mix(hu.uData, hu.uOrder, at(gold)), l.mul(2).min(1)),
      step(u, hu.uReveal.min(at(rev))).mul(b.add(float(0.9).sub(b).mul(l))),
    ));
    const object = new T.LineSegments(geo, mat);
    object.frustumCulled = false;
    object.renderOrder = 2;
    return {
      object, u: hu,
      set(i: number, [a, b, c, d]: T.Vector3[], l: number, g: number, b0: number, r: number) {
        lit[i] = l; gold[i] = g; base[i] = b0; rev[i] = r;
        let o = i * SEG * 6, px = a!.x, py = a!.y, pz = a!.z;
        for (let j = 1; j <= SEG; j++, o += 6) {
          const t = j / SEG, s = 1 - t, w0 = s * s * s, w1 = 3 * s * s * t, w2 = 3 * s * t * t, w3 = t * t * t;
          pos[o] = px; pos[o + 1] = py; pos[o + 2] = pz;
          pos[o + 3] = px = w0 * a!.x + w1 * b!.x + w2 * c!.x + w3 * d!.x;
          pos[o + 4] = py = w0 * a!.y + w1 * b!.y + w2 * c!.y + w3 * d!.y;
          pos[o + 5] = pz = w0 * a!.z + w1 * b!.z + w2 * c!.z + w3 * d!.z;
        }
        geo.attributes.position!.needsUpdate = true;
      },
    };
  }

  /* A sparse haze: dust turning round Taji (aK 0), and motes over the clusters that glimmer in place (aK 1) */
  function haze(pts: (readonly [number, number, number])[]) {
    const n = 2200, pos = new Float32Array(n * 3), d = new Float32Array(n * 4), kind = new Float32Array(n);
    for (let i = 0; i < n; i++) {
      if (i % 2) {
        const p = pick(pts);
        pos.set([p[0] + gauss() * 0.1, p[1] + gauss() * 0.1, p[2] + gauss() * 0.1], i * 3);
        kind[i] = 1;
      }
      d.set([0.26 + Math.pow(Math.random(), 1.3) * 1.0, Math.random() * TAU, gauss() * 0.03, Math.random()], i * 4);
    }
    const aD = instanced<"vec4">(d, 4), aK = instanced<"float">(kind, 1), mote = aK.greaterThan(0.5);
    const uCol = uniform(col(INK)), uWarm = uniform(col(GOLD)), uA = uniform(0.1), uS = uniform(0.018);
    const r = aD.x, a = aD.y.add(uTime.mul(0.14).mul(pow(r, -1.3))), heat = float(1).sub(aK).mul(smoothstep(1.2, 0.3, r));
    const p = select(mote, instanced<"vec3">(pos, 3), vec3(cos(a).mul(r), sin(a).mul(r), aD.z));
    const glint = select(mote, sin(uTime.mul(aD.w.add(0.6)).add(aD.y.mul(6))).mul(0.4).add(0.6), float(1));
    return dots(n, p, uS.mul(aD.w.add(0.5)), mix(uCol, uWarm, heat), uA.mul(aD.w.add(0.35)).mul(glint).mul(heat.add(1)), 0);
  }

  /* A hovered chip's rim shedding particles: half burst out once on start(), half shimmer off it while held */
  function shimmer() {
    const n = 64, d = new Float32Array(n * 4);
    for (let i = 0; i < n; i++) d.set([Math.random() * TAU, Math.random(), Math.random(), i % 2], i * 4);
    const su = { uC: uniform(new T.Vector3()), uR: uniform(0.3), uT0: uniform(-9), uA: uniform(0), uS: uniform(0.02), uCol: uniform(col(GOLD)) };
    const aD = instanced<"vec4">(d, 4), held = aD.w.greaterThan(0.5), age = uTime.sub(su.uT0);
    const life = select(held, fract(age.mul(aD.y.mul(0.3).add(0.5)).add(aD.z)), clamp(age.mul(aD.y.mul(0.8).add(0.9)), 0, 1));
    const th = aD.x.add(life.mul(aD.z.sub(0.5)).mul(0.6)), r = su.uR.mul(life.mul(aD.y.mul(0.35).add(0.25)).add(1));
    const a = su.uA.mul(smoothstep(0, 0.08, life)).mul(float(1).sub(life)).mul(select(held, 0.5, 1.2));
    const object = dots(n, su.uC.add(vec3(cos(th).mul(r), sin(th).mul(r), 0)), su.uS.mul(aD.z.mul(0.8).add(0.6)), su.uCol.rgb, a, 5);
    return {
      object,
      start(t: number) { su.uT0.value = t; },
      at(p: T.Vector3, r: number) { su.uC.value.copy(p); su.uR.value = r; },
      amount(target: number, dt: number) { su.uA.value += (target - su.uA.value) * Math.min(1, dt * 8); },
    };
  }

  const fit = () => {
    width = Math.max(1, host.clientWidth); height = Math.max(1, host.clientHeight);
    renderer.setSize(width, height, false);
    camera.aspect = width / height;
    camera.updateProjectionMatrix();
    const tan = Math.tan((FOV * Math.PI) / 360), dist = Math.max(HALF_H / tan, HALF_W / (tan * camera.aspect));
    camera.position.set(0, 0, dist);
    camera.lookAt(0, 0, 0);
    camera.updateMatrixWorld();
    uFocus.value = dist;
  };

  // a slow frame still advances the clock in real time (down to 4 fps), so the assembly settles on schedule; a hidden or
  // off-screen gap restarts at 0, so it resumes where it paused
  let looping = false, last = 0, shown = true;
  const running = () => shown && !document.hidden && !reduced;
  function tick(now: number) {
    const dt = last ? Math.min(0.25, (now - last) / 1000) : 0;
    last = now;
    if (!reduced) time += dt;
    uTime.value = time;
    frame(time, dt);
    renderer.render(scene, camera);
    if (running()) return;
    if (looping) void renderer.setAnimationLoop(null);
    park(renderer);
    looping = false;
    last = 0;
  }
  // nothing renders before init() resolves; stopped (hidden, off-screen, reduced motion), a change draws one frame
  function invalidate() {
    if (!alive || !ready || looping) return;
    if (!running()) return tick(performance.now());
    looping = true;
    void renderer.setAnimationLoop(tick);
  }

  const ro = new ResizeObserver(() => { fit(); invalidate(); });
  ro.observe(host);
  const io = new IntersectionObserver(([e]) => { shown = !!e?.isIntersecting; if (shown) invalidate(); });
  io.observe(host);
  on(document, "visibilitychange", () => { if (!document.hidden) invalidate(); });
  on(canvas, "pointermove", (e) => {
    const r = canvas.getBoundingClientRect();
    pointer.x = e.clientX - r.left; pointer.y = e.clientY - r.top; pointer.inside = true;
    pointer.ndc.set((pointer.x / r.width) * 2 - 1, -(pointer.y / r.height) * 2 + 1);
    if (reduced) invalidate();
  });
  on(canvas, "pointerleave", () => { pointer.inside = false; pointer.ndc.set(9, 9); if (reduced) invalidate(); });
  void renderer.init().then(() => {
    if (!alive) return void renderer.dispose();
    ready = true;
    canvas.dataset.backend = (renderer.backend as { isWebGPUBackend?: boolean }).isWebGPUBackend ? "webgpu" : "webgl2";
    canvas.dataset.colorSpace = drawingBuffer(renderer, canvas, p3).colorSpace;
    fit();
    invalidate();
  }, () => { void renderer.dispose(); host.remove(); });

  return {
    dispose() {
      alive = false;
      offs.forEach((f) => f());
      ro.disconnect();
      io.disconnect();
      scene.traverse((o) => {
        const mesh = o as T.Mesh;
        mesh.geometry?.dispose();
        for (const m of [mesh.material].flat().filter(Boolean) as T.Material[]) m.dispose();
      });
      textures.forEach((t) => t.dispose());
      void renderer.dispose();
      host.remove();
    },
  };
}
