// The chart's renderer on three: instances, line materials and two cameras. Everything above it speaks in bar indices
// and prices (`draw.ts`); the pane loads this file with `import()` when its first chart draws, so three stays off the page's first load.
import {
  abs,
  atan,
  attribute,
  cameraProjectionMatrix,
  ceil,
  clamp,
  float,
  floor as floorOf,
  fract,
  fwidth,
  ivec2,
  length,
  log,
  materialLineWidth,
  max,
  min,
  mix,
  mod,
  modelViewMatrix,
  modelViewProjection,
  oneMinus,
  positionGeometry,
  positionLocal,
  round,
  screenCoordinate,
  screenDPR,
  select,
  sign,
  sqrt,
  textureLoad,
  uniform,
  uv,
  varying,
  vec2,
  vec3,
  vec4,
  viewport,
  viewportOpaqueMipTexture,
  wgsl,
  wgslFn,
} from "three/tsl";
import {
  AdditiveBlending,
  type BufferAttribute,
  BufferGeometry,
  CanvasTexture,
  CircleGeometry,
  Color,
  DataTexture,
  DoubleSide,
  Float32BufferAttribute,
  FloatType,
  Group,
  HalfFloatType,
  InstancedBufferAttribute,
  InstancedBufferGeometry,
  InstancedInterleavedBuffer,
  InstancedMesh,
  InterleavedBufferAttribute,
  Line2NodeMaterial,
  type Material,
  Matrix4,
  Mesh,
  MeshBasicNodeMaterial,
  type Node,
  type Object3D,
  OrthographicCamera,
  PlaneGeometry,
  RedFormat,
  RGBAFormat,
  Scene,
  ShapeUtils,
  SRGBColorSpace,
  type Texture,
  TextureSource,
  type UniformNode,
  UnsignedByteType,
  Vector2,
  Vector4,
  WebGPURenderer,
} from "three/webgpu";
import { LineSegmentsGeometry } from "three/addons/lines/LineSegmentsGeometry.js";
import { DisplayP3ColorSpace } from "three/addons/math/ColorSpaces.js";
import { LineSegments2 } from "three/addons/lines/webgpu/LineSegments2.js";
import { colorOf } from "@taji/kit/chart/colorOf";
import { disposeRenderer, drawingBuffer, park } from "@taji/kit/chart/buffer";
import type { Strokes } from "./bricks";
import { areaOf, arrowLengths, colouredPairs, joins, pathOf, segments, type DrawnBox, type DrawnLabel, type DrawnLine, type Glyph } from "./marks";
import { fibShape, huesFor, shapeOf, type Shape } from "./drawings";
import type { DrawnObject } from "./objects";
import type { Style } from "@taji/kit/shell/tbglyphs";
import { BASE_FILL, BOX_PX, BOX_TEXT_SHRINK, BRICKS, type Baked, type Box2, type BoxTexts, CANDLED, CLOSED, COLUMN_ALPHA, type Candle, type CompareLine, GLYPH, HLC_FILL, LABEL, LEVEL_DASH, LINE_DASH, type LayerDraw, type LayerRaster, type LayerShader, type Look, MARKER, type LayerHooks, PRICE_DASH, RECT_FILL, type Renderer, SLACK, type Series, type View, type ViewWindow, ZONE_FILL, backing, bandOf, bandTop, baselineRuns, blockH, boxTextAnchor, boxTextAt, boxTextFit, boxTextFrame, byColour, closedVolume, curveThrough, dashOf, dashRuns, extendedEnds, fitPx, footDraws, heedLoss, kagiWidth, labelFont, labelFrame, markPx, markShape, markWidths, objectsStand, overPrice, pace, packAtlas, parseColour, passClip, perPriceOf, quads, reachOf, rebakeDue, rewrite, sceneOf, sceneRangeOf, seriesTail, tailBands, tailPairs, volumeBand } from "./draw";
import type { Palette } from "./palette";
import { NOT_RECORDED, OUT_OF_BOOK, type ShaderModule, type Shapes } from "@taji/plugin/layer";
import { HATCH_ALPHA, type Scale } from "@taji/plugin/layer/stock";
import type { RasterQuads } from "./layers";

// A transparent Line2 blends over a copy of its frame, which three 0.188 keeps in one page-wide texture cloned per
// renderer. Its clones share one image, so a pane reads another pane's size as its own and copies past its texture's
// edge (a WebGPU validation error); each clone gets an image of its own.
const frameCopy = (viewportOpaqueMipTexture() as unknown as { referenceNode: { defaultFramebuffer: Texture } }).referenceNode.defaultFramebuffer;
const cloneFrame = frameCopy.clone.bind(frameCopy);
frameCopy.clone = () => Object.assign(cloneFrame(), { source: new TextureSource({ width: 1, height: 1 }) });

/**
 * A fat line's clip position with each end's centre on the device-pixel grid, a half pixel in where its device width is
 * odd, as `markWidths` puts a wick. three expands the ribbon about the raw end; moving the whole end keeps its width, so
 * a level or a flat stretch lights whole rows, and a pan re-rounds here without rewriting a buffer.
 */
const onPixels = (() => {
  const end = select(positionGeometry.y.lessThan(0.5), attribute<"vec3">("instanceStart"), attribute<"vec3">("instanceEnd"));
  const clip = cameraProjectionMatrix.mul(modelViewMatrix).mul(vec4(end, 1));
  const px = clip.xy.div(clip.w).mul(0.5).add(0.5).mul(viewport.zw);
  const half = materialLineWidth.mul(screenDPR).mul(0.5);
  const shift = round(px.sub(half)).add(half).sub(px).div(viewport.zw).mul(2);
  const mvp = modelViewProjection as Node<"vec4">;
  return mvp.add(vec4(shift.mul(mvp.w), 0, 0));
})();
const sharp = (material: Line2NodeMaterial) => Object.assign(material, { vertexNode: onPixels });

/**
 * A fat line with no segments yet. Its geometry already carries the instance attributes the line's shader reads, so a
 * frame drawn before its first points compiles that shader whole (WebGL2 otherwise fails it on `vec4(0.0, 1.0)`).
 */
export const emptyLine = (material: Line2NodeMaterial) => new LineSegments2(new LineSegmentsGeometry().setPositions([]), material);

/**
 * A layer's rects as one draw: a unit quad instanced once a rect, its matrix spanning x0..x1 by y0..y1 (y less `origin`)
 * and its `rectColour` attribute the rect's straight-alpha colour. Spans are taken either way round, so every quad faces
 * the camera. `translucent` draws the layer when any rect's alpha is under 1, `opaque` otherwise.
 */
export function rectMesh(rects: NonNullable<Shapes["rects"]>, origin: number, colour: (rgba: number) => { rgb: Color; alpha: number }, materials: { opaque: Material; translucent: Material }): InstancedMesh {
  const n = rects.x0.length;
  const shape = new PlaneGeometry(1, 1);
  const colours = new Float32Array(n * 4);
  const tones = new Map<number, { rgb: Color; alpha: number }>();
  let opaque = true;
  const made = new InstancedMesh(shape, materials.opaque, n);
  made.frustumCulled = false;
  // The constructor sets every instance to identity, so a rect writes only its x and y scale and centre.
  const matrices = made.instanceMatrix.array as Float32Array;
  for (let i = 0; i < n; i++) {
    const [x0, x1, y0, y1] = [rects.x0[i]!, rects.x1[i]!, rects.y0[i]!, rects.y1[i]!];
    const at = i * 16;
    matrices[at] = Math.abs(x1 - x0);
    matrices[at + 5] = Math.abs(y1 - y0);
    matrices[at + 12] = (x0 + x1) / 2;
    matrices[at + 13] = (y0 + y1) / 2 - origin;
    const rgba = rects.rgba[i]!;
    let tone = tones.get(rgba);
    if (!tone) tones.set(rgba, (tone = colour(rgba)));
    colours.set([tone.rgb.r, tone.rgb.g, tone.rgb.b, tone.alpha], i * 4);
    if (tone.alpha < 1) opaque = false;
  }
  shape.setAttribute("rectColour", new InstancedBufferAttribute(colours, 4));
  made.material = opaque ? materials.opaque : materials.translucent;
  return made;
}

/**
 * Packs a shaded layer's per-instance world spans (`rectSpan`), `t` and every `r_<field>` (in `module.row` order) into
 * one `InstancedInterleavedBuffer` of `vec4` groups (`shade_0`, `shade_1`, …): one vertex buffer, and `ceil((1 + row) / 4)`
 * attributes beside `position`, `uv`, `rectColour`, `rectSpan` and three's four `instanceMatrix` columns, so WebGPU's 16
 * attributes hold at most 31 row fields (`MAX_ROW_FIELDS` in `shader.rs` refuses more).
 */
export function attachShadeAttributes(geometry: BufferGeometry, rects: NonNullable<Shapes["rects"]>, shader: LayerShader): void {
  const n = rects.x0.length;
  const cols = shader.module.row.map((field) => shader.attributes[`r_${field}`]);
  const groups = Math.ceil((1 + cols.length) / 4);
  const stride = 2 + groups * 4;
  const data = new Float32Array(n * stride);
  for (let i = 0; i < n; i++) {
    const base = i * stride;
    data[base] = Math.abs(rects.x1[i]! - rects.x0[i]!);
    data[base + 1] = Math.abs(rects.y1[i]! - rects.y0[i]!);
    data[base + 2] = shader.t[i] ?? 0;
    for (let k = 0; k < cols.length; k++) data[base + 3 + k] = cols[k]?.[i] ?? 0;
  }
  const interleaved = new InstancedInterleavedBuffer(data, stride);
  geometry.setAttribute("rectSpan", new InterleavedBufferAttribute(interleaved, 2, 0));
  for (let g = 0; g < groups; g++) geometry.setAttribute(`shade_${g}`, new InterleavedBufferAttribute(interleaved, 4, 2 + g * 4));
}

/** A layer's circles as `circleMesh` uploads them: centre (x, y less `origin`), radius in CSS px, ring share and its two straight-alpha colours per instance; with no `share`, 1 and `rgba` twice. */
export function circleInstances(circles: NonNullable<Shapes["circles"]>, origin: number, colour: (rgba: number) => { rgb: Color; alpha: number }) {
  const n = circles.x.length;
  const [centre, radius, colours, colours2] = [new Float32Array(n * 2), Float32Array.from(circles.rPx), new Float32Array(n * 4), new Float32Array(n * 4)];
  const share = circles.share ? Float32Array.from(circles.share) : new Float32Array(n).fill(1);
  const tones = new Map<number, { rgb: Color; alpha: number }>();
  const put = (into: Float32Array, rgba: number, i: number) => {
    let tone = tones.get(rgba);
    if (!tone) tones.set(rgba, (tone = colour(rgba)));
    into.set([tone.rgb.r, tone.rgb.g, tone.rgb.b, tone.alpha], i * 4);
  };
  for (let i = 0; i < n; i++) {
    centre[i * 2] = circles.x[i]!;
    centre[i * 2 + 1] = circles.y[i]! - origin;
    put(colours, circles.rgba[i]!, i);
    put(colours2, (circles.rgba2 ?? circles.rgba)[i]!, i);
  }
  return { centre, radius, colours, share, colours2 };
}

/** A layer's circles as one draw: a ±1 quad instanced once a circle, its `circleAt`, `circleR`, `circleColour`, `circleShare` and `circleColour2` per instance (`circleInstances`). */
export function circleMesh(circles: NonNullable<Shapes["circles"]>, origin: number, colour: (rgba: number) => { rgb: Color; alpha: number }, material: Material): Mesh {
  const { centre, radius, colours, share, colours2 } = circleInstances(circles, origin, colour);
  const quad = new PlaneGeometry(2, 2);
  const shape = new InstancedBufferGeometry();
  shape.setIndex(quad.index);
  shape.setAttribute("position", quad.getAttribute("position"));
  shape.instanceCount = circles.x.length;
  shape.setAttribute("circleAt", new InstancedBufferAttribute(centre, 2));
  shape.setAttribute("circleR", new InstancedBufferAttribute(radius, 1));
  shape.setAttribute("circleColour", new InstancedBufferAttribute(colours, 4));
  shape.setAttribute("circleShare", new InstancedBufferAttribute(share, 1));
  shape.setAttribute("circleColour2", new InstancedBufferAttribute(colours2, 4));
  const made = new Mesh(shape, material);
  made.frustumCulled = false;
  return made;
}

/** A disc lit as a sphere: `RIM` of its brightness lost at the edge, a white `GLINT` at most, `GLINT_R` of the radius about `GLINT_AT` (up and left). */
const SPHERE = { RIM: 0.45, GLINT: 0.4, GLINT_R: 0.6, GLINT_AT: [-0.38, 0.42] as const };

/** `circleMaterial`'s shading at a disc's point (x, y), each -1 to 1 from its centre with y up, in the shader's arithmetic: the factor on a wedge's colour and the white mixed over it. */
export function sphereShade(x: number, y: number): { lit: number; glint: number } {
  const z = Math.sqrt(Math.max(0, 1 - x * x - y * y));
  const g = Math.max(0, 1 - Math.hypot(x - SPHERE.GLINT_AT[0], y - SPHERE.GLINT_AT[1]) / SPHERE.GLINT_R);
  return { lit: 1 - SPHERE.RIM * (1 - z), glint: SPHERE.GLINT * g * g };
}

/**
 * The circles' material, `xScale` device px per x unit (`perIndex`, a dock's width × dpr): each quad `circleR` CSS px and a
 * device px of fringe about its centre, sized in the vertex stage so a zoom never rebuilds it; a disc filled as a pie, a wedge
 * of `circleShare` of it centred on 12 o'clock in `circleColour` and the rest in `circleColour2`, each at its own alpha, both lit
 * alike as a sphere (`sphereShade`), the edge antialiased over a device px.
 */
export function circleMaterial(xScale: Node<"float">, shared: Pick<ShadeUniforms, "pxPerPrice" | "dprPx">): MeshBasicNodeMaterial {
  const material = new MeshBasicNodeMaterial({ transparent: true });
  material.depthTest = false;
  material.depthWrite = false;
  const [at, r, share] = [attribute<"vec2">("circleAt"), attribute<"float">("circleR"), attribute<"float">("circleShare")];
  const [tone, tone2] = [attribute<"vec4">("circleColour"), attribute<"vec4">("circleColour2")];
  const rDevice = r.mul(shared.dprPx);
  const half = rDevice.add(1);
  material.positionNode = vec3(at.x.add(positionGeometry.x.mul(half).div(xScale)), at.y.add(positionGeometry.y.mul(half).div(shared.pxPerPrice)), 0);
  // The quad's own position is screen-oriented (x right, y up) whichever way the data space runs.
  const local = varying(positionGeometry.xy.mul(half));
  const fromCentre = length(local);
  const inside = clamp(rDevice.sub(fromCentre).add(0.5), 0, 1);
  // A turn from 12 o'clock, 0 to 0.5 either way.
  const turn = abs(atan(local.x, local.y).div(2 * Math.PI));
  const c = select(turn.lessThan(share.mul(0.5)), tone, tone2);
  const n = local.div(rDevice);
  const z = sqrt(max(float(1).sub(n.x.mul(n.x)).sub(n.y.mul(n.y)), 0));
  const g = max(float(1).sub(length(n.sub(vec2(...SPHERE.GLINT_AT))).div(SPHERE.GLINT_R)), 0);
  const lit = c.rgb.mul(float(1).sub(float(1).sub(z).mul(SPHERE.RIM)));
  material.colorNode = vec4(mix(lit, vec3(1, 1, 1), g.mul(g).mul(SPHERE.GLINT)), c.a.mul(inside));
  return material;
}

/** A raster's quads as `rasterMesh` uploads them: x0, x1, y0, y1 (y less `origin`) and their texel span u0, u1, v0, v1 per instance. */
export function rasterInstances(quads: RasterQuads, origin: number) {
  const n = quads.x0.length;
  const [span, texel] = [new Float32Array(n * 4), new Float32Array(n * 4)];
  for (let i = 0; i < n; i++) {
    span.set([quads.x0[i]!, quads.x1[i]!, quads.y0[i]! - origin, quads.y1[i]! - origin], i * 4);
    texel.set([quads.u0[i]!, quads.u1[i]!, quads.v0[i]!, quads.v1[i]!], i * 4);
  }
  return { span, texel };
}

/** A raster's quads as one draw: a unit quad instanced once a quad, its `rasterSpan` and `rasterTexel` per instance (`rasterInstances`). */
export function rasterMesh(quads: RasterQuads, origin: number, material: Material): Mesh {
  const { span, texel } = rasterInstances(quads, origin);
  const quad = new PlaneGeometry(1, 1);
  const shape = new InstancedBufferGeometry();
  shape.setIndex(quad.index);
  shape.setAttribute("position", quad.getAttribute("position"));
  shape.instanceCount = quads.x0.length;
  shape.setAttribute("rasterSpan", new InstancedBufferAttribute(span, 4));
  shape.setAttribute("rasterTexel", new InstancedBufferAttribute(texel, 4));
  const made = new Mesh(shape, material);
  made.frustumCulled = false;
  return made;
}

const SCALES: Record<Scale, number> = { linear: 0, sqrt: 1, log: 2 };
// Keeps a divisor positive where its two sizes meet: the shader evaluates every branch before it selects one.
const RAMP_SPAN_MIN = 1e-20;

/**
 * `rasterMaterial`'s ramp entry for size `v`, in the shader's arithmetic: `ramp.ts`'s `entry`, -1 (nothing drawn) where `v` is not
 * a positive size. With `prev`, the value one column earlier at the same price, in the book (0 or more, 0 being entry 0), the entry
 * overshoots by its change: `clamp(e + (e - e_prev), 0, 255)`.
 */
export function rasterEntry(v: number, lo: number, hi: number, top: number, scale: Scale, prev?: number): number {
  if (!(v > 0)) return -1;
  const f = [(x: number) => x, Math.sqrt, (x: number) => Math.log(x + 1)][SCALES[scale]]!;
  const at = (x: number) => {
    if (x <= lo) return 0;
    const index =
      x < hi
        ? (255 * 0.9 * (f(x) - f(lo))) / Math.max(f(hi) - f(lo), RAMP_SPAN_MIN)
        : top > hi
          ? 255 * (0.9 + (0.1 * (f(x) - f(hi))) / Math.max(f(top) - f(hi), RAMP_SPAN_MIN))
          : 229.5;
    return Math.min(Math.max(Math.floor(index + 0.5), 0), 255);
  };
  const e = at(v);
  return prev === undefined || !(prev >= 0) ? e : Math.min(Math.max(2 * e - at(prev), 0), 255);
}

/** Columns `first..last` of a `w` by `h` row-major raster, row by row: what `writeRaster` copies in. */
export function rasterColumns(value: Float32Array, w: number, h: number, first: number, last: number): Float32Array {
  const k = last - first + 1;
  const out = new Float32Array(k * h);
  for (let r = 0; r < h; r++) out.set(value.subarray(r * w + first, r * w + last + 1), r * k);
  return out;
}

/** A raster's R32F value texture (`value[r * w + c]` at texel c, r), read unfiltered, so no float-filtering feature is needed. */
const rasterTexture = (value: Float32Array, w: number, h: number) => Object.assign(new DataTexture(value, w, h, RedFormat, FloatType), { needsUpdate: true });

/** A ramp's 256 straight-alpha sRGB entries as a 256 by 1 texture, decoded to linear as it is read. */
const rampTexture = (lut: Uint8Array) => Object.assign(new DataTexture(lut, 256, 1, RGBAFormat, UnsignedByteType), { colorSpace: SRGBColorSpace, needsUpdate: true });

export type RasterMaterial = {
  material: MeshBasicNodeMaterial;
  values: ReturnType<typeof textureLoad>;
  ramp: ReturnType<typeof textureLoad>;
  size: UniformNode<"vec2">;
  lo: UniformNode<"float">;
  hi: UniformNode<"float">;
  top: UniformNode<"float">;
  scale: UniformNode<"float">;
  opacity: UniformNode<"float">;
};

/**
 * A raster's material: each fragment reads its whole texel (`textureLoad`); not recorded draws 45° hatching, 1 CSS px lines
 * 7 apart in `--ink-3` at `HATCH_ALPHA`, fixed to the screen's device px so a pan never crawls it; out of the book nothing but a 1 device px
 * edge in `--ink-3` at 60% where it meets a texel in the book above or below; a size of 0 nothing; else the ramp's entry
 * (`rasterEntry`) times `opacity`, overshot by its change from the texel one column left where that one is in the book, so a level
 * that grew draws one column brighter and one that shrank one column darker (the first column reads itself: no change). Its uniforms
 * and textures change without a rebuild.
 */
export function rasterMaterial(values: DataTexture, ramp: DataTexture, shared: Pick<ShadeUniforms, "dprPx" | "tokens">): RasterMaterial {
  const material = new MeshBasicNodeMaterial({ transparent: true, side: DoubleSide });
  material.depthTest = false;
  material.depthWrite = false;
  const [span, texel] = [attribute<"vec4">("rasterSpan"), attribute<"vec4">("rasterTexel")];
  const t = positionGeometry.xy.add(0.5);
  material.positionNode = vec3(mix(span.x, span.y, t.x), mix(span.z, span.w, t.y), 0);
  const at = varying(vec2(mix(texel.x, texel.y, t.x), mix(texel.z, texel.w, t.y)));
  const size = uniform(new Vector2(values.image.width, values.image.height));
  const [lo, hi, top, scale, opacity] = [uniform(0), uniform(0), uniform(0), uniform(SCALES.sqrt), uniform(1)];
  const texelAt = (dx: number, dy: number) => ivec2(clamp(floorOf(at).add(vec2(dx, dy)), vec2(0, 0), size.sub(1)));
  const valuesNode = textureLoad(values, texelAt(0, 0));
  const v = valuesNode.r;
  const f = (x: Node<"float">) => select(scale.equal(0), x, select(scale.equal(1), sqrt(x), log(x.add(1))));
  const entryOf = (x: Node<"float">) => {
    // Sizes at or under `lo` index from `lo`: entry 0, the ramp's floor.
    const fx = f(max(x, lo));
    const between = fx.sub(f(lo)).mul(255 * 0.9).div(max(f(hi).sub(f(lo)), RAMP_SPAN_MIN));
    const over = float(255).mul(float(0.9).add(fx.sub(f(hi)).mul(0.1).div(max(f(top).sub(f(hi)), RAMP_SPAN_MIN))));
    return clamp(floorOf(select(x.lessThanEqual(lo), float(0), select(x.lessThan(hi), between, select(top.greaterThan(hi), over, float(229.5)))).add(0.5)), 0, 255);
  };
  const e = entryOf(v);
  // Loaded through `valuesNode`, so a texture swapped into it reaches this and `inBook` too.
  const prev = textureLoad(valuesNode, texelAt(-1, 0)).r;
  const index = select(prev.greaterThanEqual(0), clamp(e.mul(2).sub(entryOf(prev)), 0, 255), e);
  const rampNode = textureLoad(ramp, ivec2(index.toInt(), 0));
  const across = screenCoordinate.x.add(screenCoordinate.y).div(shared.dprPx.mul(Math.SQRT2));
  const fromLine = min(mod(across, 7), float(7).sub(mod(across, 7))).mul(shared.dprPx);
  const muted = shared.tokens.muted;
  const hatch = vec4(muted.rgb, muted.a.mul(HATCH_ALPHA).mul(clamp(shared.dprPx.mul(0.5).add(0.5).sub(fromLine), 0, 1)));
  // Device px from the texel's lower and upper sides: under one, the fragment lies on the side's edge.
  const perPx = fwidth(at.y);
  const [below, above] = [fract(at.y).div(perPx), oneMinus(fract(at.y)).div(perPx)];
  const inBook = (dy: number) => textureLoad(valuesNode, texelAt(0, dy)).r.greaterThanEqual(0);
  const edged = inBook(-1).and(below.lessThan(1)).or(inBook(1).and(above.lessThan(1)));
  const none = vec4(0, 0, 0, 0);
  const edge = select(edged, vec4(muted.rgb, muted.a.mul(0.6)), none);
  material.colorNode = select(v.equal(NOT_RECORDED), hatch, select(v.equal(OUT_OF_BOOK), edge, select(v.greaterThan(0), vec4(rampNode.rgb, rampNode.a.mul(opacity)), none)));
  return { material, values: valuesNode, ramp: rampNode, size, lo, hi, top, scale, opacity };
}

/** A glow's strips, wide to narrow: CSS px and opacity, added as light so a heatmap row under it brightens, not greys. Two stacked faint lines stand in for a blur, which a line strip cannot draw. */
const GLOW = [
  [10, 0.3],
  [6, 0.5],
] as const;

type PassItem = { layer: number; raster: boolean; rects: boolean; segments: boolean; circles: boolean; texts: boolean };

export type LayerPassSpec = {
  slot: LayerDraw["slot"];
  band: [right: number, width: number] | null;
  shaderId: string | null;
  /** A pass of its items' `glows` alone. */
  glow?: true;
  /** A dock's box texts, drawn after the `top` scene so the last-price dash and drawings pass under their halo. */
  over?: true;
  items: PassItem[];
};

/**
 * Splits `layers` into ordered render passes per slot: on WebGPU a layer with a shader and rects gets its own pass
 * (`shaderId` non-null) at its slot's place, its raster (if any) in a plain pass before it and its segments, circles and box texts in one
 * after. On WebGL2 and for unshaded or rect-less layers every pass is plain and consecutive `foot`/`behind`/`main`/`above` items share one scene. The order is `behind`, `foot`, `main`, `dock`, `above`: the foot's volume draws over a behind heatmap.
 * A dock's box texts are each an `over` pass, last.
 * A slot's `glows` are one pass at its head: a scene draws its transparent strips after its opaque ones whatever their order, so a glow sharing the lines' scene would cover them.
 */
export function planLayerPasses(layers: readonly LayerDraw[], backend: "webgpu" | "webgl2"): LayerPassSpec[] {
  const bySlot: Record<LayerDraw["slot"], LayerPassSpec[]> = { foot: [], behind: [], main: [], dock: [], above: [] };
  const glows: Record<LayerDraw["slot"], PassItem[]> = { foot: [], behind: [], main: [], dock: [], above: [] };
  const overs: LayerPassSpec[] = [];
  const addPlain = (slot: "foot" | "behind" | "main" | "above", item: PassItem) => {
    const list = bySlot[slot];
    const tail = list.at(-1);
    // A raster draws under the shapes of the layers before it: it shares no pass with them.
    if (tail && tail.shaderId === null && tail.items.some((one) => one.raster) === item.raster) tail.items.push(item);
    else list.push({ slot, band: null, shaderId: null, items: [item] });
  };
  layers.forEach((one, layer) => {
    const rects = Boolean(one.shapes.rects?.x0.length);
    const segments = Boolean(one.shapes.segments?.some((set) => set.x0.length > 0));
    const circles = Boolean(one.shapes.circles?.x.length);
    const raster = Boolean(one.raster?.quads.x0.length);
    const texts = Boolean(one.texts?.some((set) => set.x0.length > 0));
    const shaded = backend === "webgpu" && one.shader != null && rects;
    const none = { layer, raster: false, rects: false, segments: false, circles: false, texts: false };
    const rest = { ...none, segments, circles, texts };
    if (one.slot !== "dock" && one.glows?.some((set) => set.x0.length > 0)) glows[one.slot].push(none);
    if (one.slot === "dock") {
      const dock = (shaderId: string | null, item: PassItem) => bySlot.dock.push({ slot: "dock", band: one.band, shaderId, items: [item] });
      const drawn = { ...none, segments, circles };
      if (shaded) {
        if (raster) dock(null, { ...none, raster });
        dock(one.id ?? "", { ...none, rects: true });
        if (segments || circles) dock(null, drawn);
      } else if (raster || rects || segments || circles) {
        dock(null, { ...drawn, raster, rects });
      }
      if (texts) overs.push({ slot: "dock", band: one.band, shaderId: null, over: true, items: [{ ...none, texts }] });
      return;
    }
    if (shaded) {
      if (raster) addPlain(one.slot, { ...none, raster });
      bySlot[one.slot].push({ slot: one.slot, band: null, shaderId: one.id ?? "", items: [{ ...none, rects: true }] });
      if (segments || circles || texts) addPlain(one.slot, rest);
    } else if (raster || rects || segments || circles || texts) {
      addPlain(one.slot, { ...rest, raster, rects });
    }
  });
  const slot = (at: LayerDraw["slot"]): LayerPassSpec[] => [...(glows[at].length > 0 ? [{ slot: at, band: null, shaderId: null, glow: true as const, items: glows[at] }] : []), ...bySlot[at]];
  return [...(["behind", "foot", "main", "dock", "above"] as const).flatMap(slot), ...overs];
}

export type ShadeUniforms = {
  perIndex: UniformNode<"float">;
  pxPerPrice: UniformNode<"float">;
  dprPx: UniformNode<"float">;
  tokens: Record<"up" | "down" | "ink" | "accent" | "muted", UniformNode<"vec4">>;
};

export type BuiltShadeMaterial = {
  material: MeshBasicNodeMaterial;
  styleUniforms: Map<string, UniformNode<"float">>;
  dockWidth: UniformNode<"float">;
};

/**
 * Builds a shaded layer's material from `wgslFn(module.wrapper, [wgsl(module.module)])` on WebGPU alone; returns null
 * on WebGL2 so no WGSL shade material is built and the layer draws its renderer colours.
 */
export function buildShadeMaterial(
  backend: "webgpu" | "webgl2",
  module: ShaderModule,
  style: Record<string, number>,
  slot: LayerDraw["slot"],
  bandWidth: number | null,
  shared: ShadeUniforms,
): BuiltShadeMaterial | null {
  if (backend !== "webgpu") return null;
  const groups = Math.ceil((1 + module.row.length) / 4);
  const packs = Array.from({ length: groups }, (_, g) => varying(attribute<"vec4">(`shade_${g}`)));
  const lanes = ["x", "y", "z", "w"] as const;
  const args: Record<string, Node> = {
    t: packs[0]!.x,
    quv: uv(),
    base: attribute<"vec4">("rectColour"),
    up: shared.tokens.up,
    down: shared.tokens.down,
    ink: shared.tokens.ink,
    accent: shared.tokens.accent,
    muted: shared.tokens.muted,
  };
  module.row.forEach((field, k) => {
    const at = k + 1;
    args[`r_${field}`] = packs[Math.floor(at / 4)]![lanes[at % 4]!];
  });
  const styleUniforms = new Map<string, UniformNode<"float">>();
  for (const field of module.style) {
    const key = `s_${field}`;
    const u = uniform(style[key] ?? (field === "opacity" ? 1 : 0));
    styleUniforms.set(key, u);
    args[key] = u;
  }
  const dockWidth = uniform(bandWidth ?? 1);
  const span = varying(attribute<"vec2">("rectSpan"));
  const xScale = slot === "dock" ? dockWidth.mul(shared.dprPx) : shared.perIndex;
  args.size_px = vec2(span.x.mul(xScale), span.y.mul(shared.pxPerPrice));

  const shade = wgslFn(module.wrapper, [wgsl(module.module)]);
  const material = new MeshBasicNodeMaterial({ transparent: true });
  material.depthTest = false;
  material.depthWrite = false;
  material.colorNode = shade(args) as Node<"vec4">;
  return { material, styleUniforms, dockWidth };
}

/**
 * Render `k`'s own pass's GPU ms from a frame's timestamps, `[begin, end, output begin, output end]` per render in order:
 * from the later of its start and the end of the render before it. WebGPU leaves what a pass's timestamps bracket to the
 * implementation (§ 20.4): Metal starts every pass's vertex work with the frame's first, so a pass's own start-to-end also
 * counts the wait behind every earlier pass. A render's output pass (three's colour-space pass) is the host's, not timed in.
 */
export function passMs(times: BigUint64Array, k: number): number {
  const from = [times[4 * k]!, ...(k > 0 ? [times[4 * k - 3]!, times[4 * k - 1]!] : [])].reduce((a, b) => (a > b ? a : b));
  return Number(times[4 * k + 1]! - from) / 1e6;
}

/** three's `initTimestampQuery`, an internal: each pass writes the pair of `set` that `next` answers, none for `null`. */
export const stamper =
  (set: GPUQuerySet, next: () => number | null) =>
  (_context: unknown, descriptor: { timestampWrites?: GPURenderPassTimestampWrites }): void => {
    const pair = next();
    descriptor.timestampWrites = pair === null ? undefined : { querySet: set, beginningOfPassWriteIndex: 2 * pair, endOfPassWriteIndex: 2 * pair + 1 };
  };

type ErrorScopeDevice = { pushErrorScope(filter: "validation"): void; popErrorScope(): Promise<{ message: string } | null> };

/** Runs one shader pass inside a validation error scope. */
export function runShaderPass(
  id: string,
  env: {
    device?: ErrorScopeDevice;
    isDisposed: () => boolean;
    onError?: (id: string, message: string) => void;
  },
  draw: () => void,
): boolean {
  if (env.device) env.device.pushErrorScope("validation");
  let ok = true;
  try {
    draw();
  } catch (err) {
    ok = false;
    env.onError?.(id, err instanceof Error ? err.message : String(err));
  } finally {
    if (env.device) {
      void env.device
        .popErrorScope()
        .then((err) => {
          if (!env.isDisposed() && err) env.onError?.(id, err.message);
        })
        .catch(() => {});
    }
  }
  return ok;
}

/** The passes a frame can time; a frame with more draws its shaders untimed. */
const TIMED_PASSES = 256;
// TypeScript's DOM lib types WebGPU's interfaces but not these flag namespaces.
declare const GPUBufferUsage: Record<"MAP_READ" | "COPY_SRC" | "COPY_DST" | "QUERY_RESOLVE", number>;
declare const GPUMapMode: Record<"READ", number>;

/** Candle bodies', wicks' and series lines' linear values on an HDR canvas: brighter than SDR white. */
export const HDR = 2.5;

type Sent = Pick<BufferAttribute, "array" | "updateRanges" | "addUpdateRange" | "clearUpdateRanges" | "needsUpdate">;

/** `n` values from `start` sent on the next frame. A mesh no frame draws keeps its ranges, so the one a tick repeats is not added again. */
export function sendPart(data: Sent, start: number, n: number): void {
  const last = data.updateRanges.at(-1);
  if (last?.start !== start || last.count !== n) data.addUpdateRange(start, n);
  data.needsUpdate = true;
}

/** Every value sent on the next frame, as a range of its own: three sends the ranges alone where a tick has added one. */
export function sendWhole(data: Sent): void {
  data.clearUpdateRanges();
  data.addUpdateRange(0, data.array.length);
  data.needsUpdate = true;
}

/**
 * `p3`: the screen is wide-gamut, so the canvas outputs Display-P3 where its context takes it. `hdr`: the screen is HDR,
 * so a WebGPU canvas is half-float with extended tone mapping (three configures both for a half-float output). `onLost`:
 * the GPU device or context is gone (a GPU process crash, a driver reset), never by this renderer's `dispose`.
 */
export async function createRenderer(
  canvas: HTMLCanvasElement,
  opts: { forceWebGL: boolean; palette: Palette; p3: boolean; hdr: boolean; onLost: () => void } & LayerHooks,
): Promise<Renderer> {
  const renderer = new WebGPURenderer({ canvas, antialias: true, forceWebGL: opts.forceWebGL, outputType: opts.hdr ? HalfFloatType : undefined });
  const unheed = heedLoss(renderer, opts.onLost);
  await renderer.init();
  const rawBackend = renderer.backend as unknown as {
    isWebGPUBackend?: boolean;
    device?: ErrorScopeDevice & GPUDevice;
    initTimestampQuery: ReturnType<typeof stamper>;
  };
  const isWebGPU = Boolean(rawBackend.isWebGPUBackend);
  let shaderTime = opts.onShaderTime;
  let shaderError = opts.onShaderError;
  let textsHook = opts.onTexts;
  let disposed = false;
  // A frame's passes write their timestamps here, not to three's pool, which keeps one span per timer, not each pass's (`passMs`).
  const device = isWebGPU && rawBackend.device!.features.has("timestamp-query") ? rawBackend.device! : null;
  const stamps = device && {
    set: device.createQuerySet({ type: "timestamp", count: 4 * TIMED_PASSES }),
    resolve: device.createBuffer({ size: 32 * TIMED_PASSES, usage: GPUBufferUsage.QUERY_RESOLVE | GPUBufferUsage.COPY_SRC }),
    read: device.createBuffer({ size: 32 * TIMED_PASSES, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ }),
  };
  /** The query pair the next render pass writes: a render's own pass the even one, its output pass, begun after it, the odd. */
  let pair: number | null = null;
  let reading = false;
  if (stamps) {
    rawBackend.initTimestampQuery = stamper(stamps.set, () => {
      const now = pair;
      if (pair !== null) pair = pair % 2 === 0 ? pair + 1 : null;
      return now;
    });
  }
  const output = drawingBuffer(renderer, canvas, opts.p3);
  const p3 = output.colorSpace === DisplayP3ColorSpace;
  const boost = output.toneMapping === "extended" ? HDR : 1;
  const tint = (css: string) => colorOf(css, p3);
  renderer.setClearColor(new Color(), 0);

  /** The tokens' colours, replaced whole on a theme switch (`setPalette`). */
  let palette = opts.palette;
  let GROUND = tint(palette.ground);
  let PRICE_LINE = tint(palette.priceLine);
  let UP = tint(palette.up);
  let DOWN = tint(palette.down);
  let WICK_UP = UP;
  let WICK_DOWN = DOWN;
  let RIM_UP = UP;
  let RIM_DOWN = DOWN;
  let HOLLOW = tint(palette.ground);
  let BAR_UP = UP;
  let BAR_DOWN = DOWN;
  let COL_UP = UP;
  let COL_DOWN = DOWN;
  let BRICK_UP = UP;
  let BRICK_DOWN = DOWN;
  let HILO = UP;
  let LINE = UP;
  let look: Look = {
    bodyUp: palette.up,
    bodyDown: palette.down,
    borderUp: palette.up,
    borderDown: palette.down,
    wickUp: palette.up,
    wickDown: palette.down,
    body: true,
    border: false,
    wick: true,
    prevClose: false,
    lastLine: true,
    ground: palette.ground,
    barUp: palette.up,
    barDown: palette.down,
    hlcBars: false,
    line: palette.series[0]!,
    area: palette.series[0]!,
    hlcHigh: palette.up,
    hlcLow: palette.down,
    hlcClose: palette.series[0]!,
    baselineTop: palette.up,
    baselineBottom: palette.down,
    baselineLevel: 50,
    columnUp: palette.up,
    columnDown: palette.down,
    columnPrevClose: true,
    highLow: palette.series[0]!,
    brickUp: palette.up,
    brickDown: palette.down,
  };

  const scene = new Scene();
  // The main series' own marks, which the series row's Hide drops whole; the drawings and indicators stay in `scene`.
  const main = new Group();
  scene.add(main);
  const camera = new OrthographicCamera(0, 1, 1, 0, -10, 10);
  // The volume histogram has its own price range — a count, not a price — so it
  // has its own scene and its own camera over the same index window.
  const volumeScene = new Scene();
  // A price-pane bgcolor goes behind the volume columns, in a scene of its own drawn first through the price camera.
  const backScene = new Scene();
  // The drawings and last-price line drawn after the plugin layers' passes (`setLayers`).
  const top = new Scene();
  /** The last-price line, which the series row's Hide drops with `main`. */
  const over = new Group();
  top.add(over);
  /** A dock's band: x 0..1 across it, y the price camera's. */
  const dockCamera = new OrthographicCamera(0, 1, 1, 0, -10, 10);
  const volumeCamera = new OrthographicCamera(0, 1, 1, 0, -10, 10);
  /** The `foot` layers' camera: the price's x, y 0..1 up the volume band's strip (`price − origin`, as every layer's y). */
  const footCamera = new OrthographicCamera(0, 1, 1, 0, -10, 10);
  // Each subplot strip is its own value range: a scene and camera of its own,
  // drawn into its band of the plot, made as strips appear.
  const stripScenes: Scene[] = [];
  const stripCameras: OrthographicCamera[] = [];
  /** Each strip's device px per value, which sizes its marks as `pxPerPrice` does the price's. */
  const stripPx: (typeof pxPerPrice)[] = [];
  /** Each strip's camera bottom and top, as `floor` and `viewTop` are the price's. */
  const stripEnds: [typeof pxPerPrice, typeof pxPerPrice][] = [];
  const strips = (n: number) => {
    while (stripScenes.length < n) {
      stripScenes.push(new Scene());
      stripCameras.push(new OrthographicCamera(0, 1, 1, 0, -10, 10));
      stripPx.push(uniform(1));
      stripEnds.push([uniform(0), uniform(1)]);
    }
  };
  const geometry = new PlaneGeometry(1, 1);
  /** The plane with z = y: an instance's z scale, its price span, reaches a body's vertex as `positionLocal.z`. */
  const rowGeometry = geometry.clone();
  const corners = rowGeometry.getAttribute("position");
  for (let n = 0; n < corners.count; n++) corners.setZ(n, corners.getY(n));

  // A mark is a PIXEL fact: its width and both its edges are whole device
  // pixels, or every edge is a half-lit blend of the mark and the ground (a
  // haze). The snap is in the
  // vertex path off three uniforms — the view's left edge, the pixels a slot is
  // worth, and the width — so a pan re-rounds without touching a buffer.
  // `positionNode` runs AFTER the instance matrix in three 0.188, so
  // `positionLocal.x` is the bar's own index plus the plane's ±0.5.
  const viewLeft = uniform(0);
  const perIndex = uniform(1);
  const bodyPx = uniform(1);
  const innerPx = uniform(1);
  const wickPx = uniform(1);
  const insetPx = uniform(0);
  const rowsPx = uniform(1);
  const gapPx = uniform(1);
  /** 1 while a wick tiles its slot (`markWidths`' `tiled`), else 0. */
  const wickTiles = uniform(0);
  const flush = uniform(0);
  const viewTop = uniform(1);
  const pxPerPrice = uniform(1);
  /** The plot's foot in price, set with the camera: where Area's wash and the Columns stand. */
  const floor = uniform(0);
  /**
   * A mark `widthPx` wide. A body's rows (`inset` given: the rim 0, the body inside it its thickness) are whole device
   * rows from its open to its close, at least `rowsPx` (a doji's flat bar), less `inset` at each end; its geometry carries
   * its price span in z (`rowGeometry`). A column runs from `floor` up to its price; a tiled one fills its slot less `gapPx`.
   */
  const shaped = (
    widthPx: typeof bodyPx,
    options?: { transparent: boolean; opacity: number },
    { inset, column = false, tiled = false, tiles, gap = gapPx, wall }: { inset?: typeof insetPx | number; column?: boolean; tiled?: boolean; tiles?: typeof wickTiles; gap?: typeof gapPx; wall?: [typeof floor, typeof floor] } = {},
  ) => {
    const material = new MeshBasicNodeMaterial(options);
    const centre = positionLocal.x.sub(positionGeometry.x);
    const left = round(centre.sub(viewLeft).mul(perIndex).sub(widthPx.mul(0.5)));
    const slotLeft = centre.sub(viewLeft).sub(0.5).mul(perIndex);
    const tileLeft = round(slotLeft).add(floorOf(gap.mul(0.5)));
    const tileRight = max(round(slotLeft.add(perIndex)).sub(ceil(gap.mul(0.5))), tileLeft.add(1));
    const tile = select(positionGeometry.x.lessThan(0), tileLeft, tileRight);
    const fixed = left.add(positionGeometry.x.add(0.5).mul(widthPx));
    const x = (tiled ? tile : tiles ? select(tiles.greaterThan(0.5), tile, fixed) : fixed)
      .div(perIndex)
      .add(viewLeft);
    let y = wall ? select(positionGeometry.y.lessThan(0), wall[0], wall[1]) : column ? select(positionGeometry.y.lessThan(0), floor, positionLocal.y) : positionLocal.y;
    if (inset !== undefined) {
      const half = positionLocal.z.div(positionGeometry.y).mul(0.5);
      const mid = positionLocal.y.sub(positionLocal.z);
      const spanTop = round(viewTop.sub(mid.add(half)).mul(pxPerPrice));
      const spanBottom = round(viewTop.sub(mid.sub(half)).mul(pxPerPrice));
      const short = spanBottom.sub(spanTop).lessThan(rowsPx);
      const top = select(short, round(viewTop.sub(mid).mul(pxPerPrice).sub(rowsPx.mul(0.5))), spanTop).add(inset);
      const bottom = max(select(short, top.sub(inset).add(rowsPx), spanBottom).sub(inset), top);
      y = viewTop.sub(select(positionGeometry.y.greaterThan(0), top, bottom).div(pxPerPrice));
    }
    material.positionNode = vec3(x, y, inset === undefined ? positionLocal.z : 0);
    return flat(material);
  };
  // Bodies draw over the wicks, so a hollow body stays open inside: the wick stops at the rim.
  const bodyMaterial = shaped(innerPx, undefined, { inset: insetPx });
  const rimMaterial = shaped(bodyPx, undefined, { inset: 0 });
  const wickMaterial = shaped(wickPx, undefined, { tiles: wickTiles, gap: flush });
  const volumeMaterial = shaped(wickPx, { transparent: true, opacity: palette.volumeAlpha }, { tiled: true });
  // Columns and an indicator's histogram tile their slot less the gap, as the volume's (at 2x the step
  // less 2 device px, alternating 6 and 7 at 8.6).
  const columnMaterial = shaped(bodyPx, { transparent: true, opacity: COLUMN_ALPHA }, { column: true, tiled: true });
  const histogramMaterial = shaped(wickPx, undefined, { tiled: true });
  /** The thin histogram bars: a width's device px, w × `--stroke`, and its opaque material. */
  const thinPx = (width: number) => Math.max(1, Math.round(width * palette.stroke * dpr));
  const thinBars = new Map<number, { px: typeof wickPx; material: MeshBasicNodeMaterial }>();
  const thinOf = (width: number) => {
    let one = thinBars.get(width);
    if (!one) {
      const px = uniform(thinPx(width));
      one = { px, material: shaped(px) };
      thinBars.set(width, one);
    }
    return one;
  };
  /** A colour word as `tint` and its alpha (`parseColour`). */
  const hued = (word: string) => {
    const { rgb, alpha } = parseColour(word, palette);
    return { rgb: tint(rgb), alpha };
  };
  // Volume candles' bodies are as wide as their volume, a fraction of the slot in the instance's own x scale.
  const fatMaterial = flat(new MeshBasicNodeMaterial());
  // A Line with markers dot: `markerPx` device px across, wherever the scale stands.
  const markerPx = uniform(1);
  const dotMaterial = (() => {
    const material = new MeshBasicNodeMaterial();
    const x = positionLocal.x.sub(positionGeometry.x).add(positionGeometry.x.mul(markerPx).div(perIndex));
    const y = positionLocal.y.sub(positionGeometry.y).add(positionGeometry.y.mul(markerPx).div(pxPerPrice));
    material.positionNode = vec3(x, y, positionLocal.z);
    return flat(material);
  })();
  const dotGeometry = new CircleGeometry(0.5, 12);
  // Four segments from angle 0: corners at the unit square's edge midpoints, a diamond.
  const diamondGeometry = new CircleGeometry(0.5, 4);
  // A cross is two bars over the unit square: z 0 the horizontal one, z 1 the vertical; the material sizes each bar's long side
  // by the mark and its short side by the arm.
  const crossGeometry = new BufferGeometry();
  crossGeometry.setAttribute(
    "position",
    new Float32BufferAttribute(
      [-0.5, -0.5, 0, 0.5, -0.5, 0, 0.5, 0.5, 0, -0.5, -0.5, 0, 0.5, 0.5, 0, -0.5, 0.5, 0, -0.5, -0.5, 1, 0.5, -0.5, 1, 0.5, 0.5, 1, -0.5, -0.5, 1, 0.5, 0.5, 1, -0.5, 0.5, 1],
      3,
    ),
  );
  /** Each (style, width)'s mark size and cross arm in device px, set in `sizeMarks`. */
  const markSizes = new Map<string, { size: typeof markerPx; arm: typeof markerPx; style: "circles" | "cross"; width: number }>();
  const markSize = (style: "circles" | "cross", width: number) => {
    const key = `${style}|${width}`;
    let one = markSizes.get(key);
    if (!one) {
      one = { size: uniform(markPx(style, width, dpr)), arm: uniform(Math.max(1, Math.round(width * dpr))), style, width };
      markSizes.set(key, one);
    }
    return one;
  };
  /** A mark material as `dotMaterial`, over its scene's px per value (`pxPerPrice`, a strip's `stripPx`) and camera top (`viewTop`, a strip's end); a cross's arms `arm` px thick. Each edge lands on a whole device px, as a bar's does (`shaped`). */
  const markMaterial = (style: "circles" | "cross", width: number, perValue: typeof pxPerPrice, top: typeof viewTop, options?: { transparent: boolean; opacity: number }) => {
    const { size, arm } = markSize(style, width);
    const material = new MeshBasicNodeMaterial(options);
    const across = style === "cross" ? positionGeometry.z.greaterThan(0.5) : null;
    const [w, h] = across ? [select(across, arm, size), select(across, size, arm)] : [size, size];
    const left = round(positionLocal.x.sub(positionGeometry.x).sub(viewLeft).mul(perIndex).sub(w.mul(0.5)));
    const x = left.add(positionGeometry.x.add(0.5).mul(w)).div(perIndex).add(viewLeft);
    const above = round(top.sub(positionLocal.y.sub(positionGeometry.y)).mul(perValue).sub(h.mul(0.5)));
    const y = top.sub(above.add(h.mul(0.5).sub(positionGeometry.y.mul(h))).div(perValue));
    material.positionNode = vec3(x, y, 0);
    return flat(material);
  };
  /** The opaque mark materials, shared by scene, style and width. */
  const markMaterials = new Map<string, MeshBasicNodeMaterial>();
  /** The device px per CSS px, which sizes a script's arrows. */
  const dprPx = uniform(1);
  /** A script candle's body, whole device px wide over its world span, so in any scene. */
  const plotBodyMaterial = shaped(bodyPx);
  /** A bgcolor's rows tile their slots edge to edge. */
  const noGap = uniform(0);
  /** A bgcolor's slot, bottom to top of its scene (`wall`, its camera's ends). */
  const backdrop = (opacity: number, wall: [typeof floor, typeof floor]) => shaped(wickPx, { transparent: opacity < 1, opacity }, { tiled: true, gap: noGap, wall });
  /** Per scale (`pxPerPrice`, a strip's `stripPx`), a script bar's open (z −1, left) and close (z 1, right) ticks: `tickPx` beside the wick, a wick thick. */
  const sideTicks = new Map<typeof pxPerPrice, MeshBasicNodeMaterial>();
  const sideTick = (perValue: typeof pxPerPrice) => {
    let material = sideTicks.get(perValue);
    if (!material) {
      material = new MeshBasicNodeMaterial();
      const side = positionLocal.z.sub(positionGeometry.z);
      const x = positionLocal.x.sub(positionGeometry.x).add(side.mul(wickPx.mul(0.5).add(positionGeometry.x.add(0.5).mul(tickPx))).div(perIndex));
      const y = positionLocal.y.sub(positionGeometry.y).add(positionGeometry.y.mul(wickPx).div(perValue));
      material.positionNode = vec3(x, y, 0);
      sideTicks.set(perValue, flat(material));
    }
    return material;
  };
  /** A char's square in device px. */
  const glyphPx = uniform(1);
  const glyphs = new Map<string, CanvasTexture>();
  /** `char` white on clear, which an instance's colour tints. */
  const glyphTexture = (char: string) => {
    let texture = glyphs.get(char);
    if (!texture) {
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = 64;
      const ctx = canvas.getContext("2d")!;
      Object.assign(ctx, { fillStyle: "#fff", font: "52px sans-serif", textAlign: "center", textBaseline: "middle" });
      ctx.fillText(char, 32, 34);
      texture = new CanvasTexture(canvas);
      glyphs.set(char, texture);
    }
    return texture;
  };
  /** A char's glyph `glyphPx` square: above or below its value by a little over half itself, or centred on it. */
  const glyphMaterial = (glyph: Glyph, perValue: typeof pxPerPrice, opacity: number) => {
    const material = new MeshBasicNodeMaterial({ map: glyphTexture(glyph.char), transparent: true, opacity });
    const lift = glyph.at === "above" ? 0.6 : glyph.at === "below" ? -0.6 : 0;
    const x = positionLocal.x.sub(positionGeometry.x).add(positionGeometry.x.mul(glyphPx).div(perIndex));
    const y = positionLocal.y.sub(positionGeometry.y).add(positionGeometry.y.add(lift).mul(glyphPx).div(perValue));
    material.positionNode = vec3(x, y, 0);
    return flat(material);
  };
  /**
   * The plotarrow in CSS px: its tip 2 px off its anchor (an up arrow under it), a 7 × 5 head, a 2 px shaft whose foot is the
   * instance's z scale (its length) past the tip (z ∓1); a down arrow mirrors it.
   */
  const arrowShape = (dir: 1 | -1) => {
    const [tip, head, half, shaft] = [-2 * dir, 5 * dir, 3.5, 1];
    const base = tip - head;
    const shape = new BufferGeometry();
    const corners = [0, tip, 0, -half, base, 0, half, base, 0];
    const stem = [-shaft, base, 0, shaft, base, 0, shaft, tip, -dir, -shaft, base, 0, shaft, tip, -dir, -shaft, tip, -dir];
    shape.setAttribute("position", new Float32BufferAttribute([...corners, ...stem], 3));
    return shape;
  };
  const arrowUp = arrowShape(1);
  const arrowDown = arrowShape(-1);
  const arrowMaterials = new Map<typeof pxPerPrice, MeshBasicNodeMaterial>();
  const arrowMaterial = (perValue: typeof pxPerPrice) => {
    let material = arrowMaterials.get(perValue);
    if (!material) {
      material = new MeshBasicNodeMaterial({ side: DoubleSide });
      const x = positionLocal.x.sub(positionGeometry.x).add(positionGeometry.x.mul(dprPx).div(perIndex));
      const y = positionLocal.y.sub(positionGeometry.y).add(positionGeometry.y.add(positionLocal.z).mul(dprPx).div(perValue));
      material.positionNode = vec3(x, y, 0);
      arrowMaterials.set(perValue, flat(material));
    }
    return material;
  };

  /** A script's labels and box texts: an atlas quad's vertex `positionGeometry` CSS px off its `anchor` (index, value). */
  const spriteMaterial = (map: Texture, perValue: typeof pxPerPrice, perX: Node<"float"> = perIndex) => {
    const material = new MeshBasicNodeMaterial({ map, transparent: true, side: DoubleSide });
    const anchor = attribute("anchor", "vec2");
    material.positionNode = vec3(anchor.x.add(positionGeometry.x.mul(dprPx).div(perX)), anchor.y.add(positionGeometry.y.mul(dprPx).div(perValue)), 0);
    return flat(material);
  };
  /** A script line's arrowheads: a vertex `positionGeometry` CSS px along (x) and across (y) its line's on-screen direction `dir` from its `tip`, in its `colour`. */
  const headMaterials = new Map<typeof pxPerPrice, MeshBasicNodeMaterial>();
  const headMaterial = (perValue: typeof pxPerPrice) => {
    let material = headMaterials.get(perValue);
    if (!material) {
      material = new MeshBasicNodeMaterial({ side: DoubleSide });
      material.colorNode = vec4(varying(attribute("colour", "vec3")), 1);
      const [tip, dir] = [attribute("tip", "vec2"), attribute("dir", "vec2")];
      const [sx, sy] = [dir.x.mul(perIndex), dir.y.mul(perValue)];
      const length = max(sx.mul(sx).add(sy.mul(sy)).sqrt(), 1e-9);
      const [ux, uy] = [sx.div(length), sy.div(length)];
      const [g, h] = [positionGeometry.x, positionGeometry.y];
      const x = tip.x.add(ux.mul(g).sub(uy.mul(h)).mul(dprPx).div(perIndex));
      const y = tip.y.add(uy.mul(g).add(ux.mul(h)).mul(dprPx).div(perValue));
      material.positionNode = vec3(x, y, 0);
      headMaterials.set(perValue, flat(material));
    }
    return material;
  };
  /**
   * Pictures packed in shelves into pages of canvases at `scale` device px per CSS px (`packAtlas`); each item's quad is its
   * picture's frame about its anchor, a page one mesh. Items naming one `key` share one picture.
   */
  const atlas = () => {
    const scale = Math.max(2, Math.ceil(dpr));
    const pictures: { w: number; h: number; paint(ctx: CanvasRenderingContext2D): void }[] = [];
    const keyed = new Map<string, number>();
    const items: { w: number; h: number; ax: number; ay: number; at: [number, number]; picture: number }[] = [];
    return {
      add(frame: { w: number; h: number; ax: number; ay: number }, at: [number, number], paint: (ctx: CanvasRenderingContext2D) => void, key?: string) {
        let picture = key === undefined ? undefined : keyed.get(key);
        if (picture === undefined) {
          picture = pictures.push({ w: frame.w, h: frame.h, paint }) - 1;
          if (key !== undefined) keyed.set(key, picture);
        }
        items.push({ ...frame, at, picture });
      },
      build(perValue: typeof pxPerPrice, perX?: Node<"float">): Mesh[] {
        const { pages, places } = packAtlas(pictures, scale);
        return pages.map(({ width, height }, page) => {
          const canvas = document.createElement("canvas");
          [canvas.width, canvas.height] = [width, height];
          const ctx = canvas.getContext("2d")!;
          pictures.forEach((one, n) => {
            const place = places[n]!;
            if (place.page !== page) return;
            ctx.save();
            ctx.translate(place.x + 1, place.y + 1);
            ctx.scale(place.scale, place.scale);
            one.paint(ctx);
            ctx.restore();
          });
          const [position, anchor, uv, index]: number[][] = [[], [], [], []];
          let k = 0;
          for (const one of items) {
            const place = places[one.picture]!;
            if (place.page !== page) continue;
            const [u0, u1] = [(place.x + 1) / width, (place.x + 1 + one.w * place.scale) / width];
            const [v0, v1] = [1 - (place.y + 1) / height, 1 - (place.y + 1 + one.h * place.scale) / height];
            const [l, r, t, b] = [-one.ax, one.w - one.ax, one.ay, one.ay - one.h];
            position.push(l, t, 0, r, t, 0, r, b, 0, l, b, 0);
            for (let m = 0; m < 4; m++) anchor.push(...one.at);
            uv.push(u0, v0, u1, v0, u1, v1, u0, v1);
            index.push(4 * k, 4 * k + 1, 4 * k + 2, 4 * k, 4 * k + 2, 4 * k + 3);
            k++;
          }
          const texture = new CanvasTexture(canvas);
          texture.colorSpace = SRGBColorSpace;
          const shape = new BufferGeometry();
          shape.setAttribute("position", new Float32BufferAttribute(position, 3));
          shape.setAttribute("anchor", new Float32BufferAttribute(anchor, 2));
          shape.setAttribute("uv", new Float32BufferAttribute(uv, 2));
          shape.setIndex(index);
          const made = new Mesh(shape, spriteMaterial(texture, perValue, perX));
          made.renderOrder = 2;
          return made;
        });
      },
    };
  };
  /** `text`'s lines and block size in CSS px at `px`, or at the largest that fits `box` (its w × h in px) where that is given. */
  const measure = (() => {
    const ctx = document.createElement("canvas").getContext("2d")!;
    const wide = (lines: string[], px: number) => {
      ctx.font = `${px}px ${labelFont()}`;
      return Math.max(0, ...lines.map((line) => ctx.measureText(line).width));
    };
    return (text: string, px: number, box?: [w: number, h: number]) => {
      const lines = text === "" ? [] : text.split("\n");
      if (box) px = fitPx(wide(lines, 100) / 100, lines.length, box[0], box[1]);
      return { lines, px, w: Math.ceil(wide(lines, px)), h: blockH(lines.length, px) };
    };
  })();
  /** A CSS colour and alpha off a word; null none. */
  const css = (word: string | null): [string, number] | null => {
    if (!word) return null;
    const { rgb, alpha } = parseColour(word, palette);
    return [rgb, alpha];
  };
  /** `text`'s lines in `color` inside `box`, each aligned within it. */
  const paintText = (ctx: CanvasRenderingContext2D, text: ReturnType<typeof measure>, box: Box2, color: string, align: "left" | "center" | "right", outline?: string) => {
    const fill = css(color);
    if (!fill) return;
    ctx.font = `${text.px}px ${labelFont()}`;
    ctx.textBaseline = "middle";
    ctx.textAlign = align;
    const x = align === "left" ? box.x : align === "right" ? box.x + box.w : box.x + box.w / 2;
    text.lines.forEach((line, k) => {
      const y = box.y + (k + 0.5) * text.px * 1.25;
      if (outline) {
        const edge = css(outline);
        if (edge) Object.assign(ctx, { strokeStyle: edge[0], globalAlpha: edge[1], lineWidth: 3, lineJoin: "round" }), ctx.strokeText(line, x, y);
      }
      Object.assign(ctx, { fillStyle: fill[0], globalAlpha: fill[1] });
      ctx.fillText(line, x, y);
    });
  };
  /** A label's shape in its colour inside `box`: the `label.style_*` shapes. */
  const paintShape = (ctx: CanvasRenderingContext2D, style: string, box: Box2) => {
    const [x, y, w, h] = [box.x, box.y, box.w, box.h];
    const [cx, cy] = [x + w / 2, y + h / 2];
    ctx.beginPath();
    const poly = (...points: number[]) => {
      ctx.moveTo(points[0]!, points[1]!);
      for (let k = 2; k < points.length; k += 2) ctx.lineTo(points[k]!, points[k + 1]!);
      ctx.closePath();
      ctx.fill();
    };
    const strokeOf = (width: number, ...points: number[]) => {
      ctx.lineWidth = width;
      for (let k = 0; k < points.length; k += 4) ctx.moveTo(points[k]!, points[k + 1]!), ctx.lineTo(points[k + 2]!, points[k + 3]!);
      ctx.stroke();
    };
    switch (style) {
      case "triangleup":
        return poly(cx, y, x + w, y + h, x, y + h);
      case "triangledown":
        return poly(x, y, x + w, y, cx, y + h);
      case "circle":
        ctx.arc(cx, cy, w / 2, 0, 2 * Math.PI);
        return ctx.fill();
      case "square":
        return poly(x + w * 0.1, y + h * 0.1, x + w * 0.9, y + h * 0.1, x + w * 0.9, y + h * 0.9, x + w * 0.1, y + h * 0.9);
      case "diamond":
        return poly(cx, y, x + w, cy, cx, y + h, x, cy);
      case "xcross":
        return strokeOf(Math.max(2, w / 8), x, y, x + w, y + h, x + w, y, x, y + h);
      case "cross":
        return strokeOf(Math.max(2, w / 8), cx, y, cx, y + h, x, cy, x + w, cy);
      case "flag":
        strokeOf(Math.max(1.5, w / 12), x + w * 0.2, y + h, x + w * 0.2, y);
        ctx.beginPath();
        return poly(x + w * 0.2, y, x + w, y + h * 0.3, x + w * 0.2, y + h * 0.6);
      case "arrowup":
        strokeOf(1.5, cx, y + 2, cx, y + h);
        ctx.beginPath();
        return poly(cx, y, cx + 3, y + 4, cx - 3, y + 4);
      case "arrowdown":
        strokeOf(1.5, cx, y, cx, y + h - 2);
        ctx.beginPath();
        return poly(cx, y + h, cx + 3, y + h - 4, cx - 3, y + h - 4);
    }
  };
  /** A label drawn into `pictures` at its point, `abovebar` and `belowbar` on its bar's high or low where the price pane holds it. */
  const addLabel = (pictures: ReturnType<typeof atlas>, label: DrawnLabel, at: "volume" | "price" | number, shift: number) => {
    const text = measure(label.text, LABEL[label.size].px);
    const frame = labelFrame(label.style, label.size, text);
    const bar = at === "price" && Number.isInteger(label.i) && candles[label.i]?.i === label.i ? candles[label.i] : undefined;
    const y = label.yloc === "abovebar" && bar ? bar.h : label.yloc === "belowbar" && bar ? bar.l : label.y;
    // Above its bar the label stands on the point; below, it hangs from it.
    const ay = label.yloc === "abovebar" ? frame.h : label.yloc === "belowbar" ? 0 : frame.ay;
    pictures.add({ ...frame, ay }, [label.i, y - shift], (ctx) => {
      const fill = css(label.color);
      if (fill) Object.assign(ctx, { fillStyle: fill[0], strokeStyle: fill[0], globalAlpha: fill[1] });
      if (frame.bubble && fill) {
        ctx.beginPath();
        ctx.roundRect(frame.bubble.x, frame.bubble.y, frame.bubble.w, frame.bubble.h, 3);
        ctx.fill();
        if (frame.pointer) {
          const p = frame.pointer;
          ctx.beginPath();
          ctx.moveTo(p[0]!, p[1]!);
          ctx.lineTo(p[2]!, p[3]!);
          ctx.lineTo(p[4]!, p[5]!);
          ctx.closePath();
          ctx.fill();
        }
      }
      if (frame.shape && fill) paintShape(ctx, label.style, frame.shape);
      paintText(ctx, text, frame.text, label.textcolor, label.textalign, label.style === "text_outline" ? label.color : undefined);
    });
  };

  // A bar's open and close ticks: an instance sits a quarter slot left (open)
  // or right (close) of its index, which picks the side; each abuts the wick's
  // snapped edge and fills exactly one wick width of device rows, or it blurs
  // across two at half colour.
  const tickPx = uniform(1);
  const tickMaterial = (() => {
    const material = new MeshBasicNodeMaterial();
    const centre = positionLocal.x.sub(positionGeometry.x);
    const bar = round(centre);
    const side = sign(centre.sub(bar));
    const wickLeft = round(bar.sub(viewLeft).mul(perIndex).sub(wickPx.mul(0.5)));
    const left = wickLeft.add(side.add(1).mul(0.5).mul(wickPx.add(tickPx))).sub(tickPx);
    const x = left.add(positionGeometry.x.add(0.5).mul(tickPx)).div(perIndex).add(viewLeft);
    const row = round(viewTop.sub(positionLocal.y.sub(positionGeometry.y)).mul(pxPerPrice).sub(wickPx.mul(0.5)));
    const y = viewTop.sub(row.add(wickPx.mul(0.5)).sub(positionGeometry.y.mul(wickPx)).div(pxPerPrice));
    material.positionNode = vec3(x, y, positionLocal.z);
    return flat(material);
  })();
  // A material's colour multiplies each instance's: a candle's or bar's own marks alone pass SDR white.
  for (const material of [bodyMaterial, rimMaterial, wickMaterial, tickMaterial, fatMaterial]) material.color.setScalar(boost);

  // Line and Area: one strip of closes in the first series colour. Area's fill
  // is a wash to the plot's bottom: a vertex with z = 1 drops to `floor`, the
  // camera's bottom, so a pan never rewrites the buffer, and fades out there,
  // so the volume under it reads untinted.
  const closeLine = emptyLine(flat(new Line2NodeMaterial({ color: tint(palette.series[0]!), linewidth: palette.stroke, worldUnits: false })));
  closeLine.frustumCulled = false;
  main.add(closeLine);
  const areaMaterial = flat(
    new MeshBasicNodeMaterial({ color: tint(palette.series[0]!), transparent: true }),
  );
  const areaAlpha = uniform(palette.volumeAlpha);
  areaMaterial.opacityNode = areaAlpha.mul(oneMinus(varying(positionGeometry.z)));
  areaMaterial.positionNode = vec3(positionLocal.x, select(positionLocal.z.greaterThan(0.5), floor, positionLocal.y), 0);
  const area = new Mesh(new BufferGeometry(), areaMaterial);
  area.frustumCulled = false;
  area.renderOrder = -1;
  main.add(area);

  let rims = mesh(main, rimMaterial, 1, -0.5, rowGeometry);
  let bodies = mesh(main, bodyMaterial, 1, 0.5, rowGeometry);
  let wicks = mesh(main, wickMaterial, 1);
  let volumes = mesh(volumeScene, volumeMaterial, 1);
  let ticks = mesh(main, tickMaterial, 2);
  let columns = mesh(main, columnMaterial, 1, -1);
  let fats = mesh(main, fatMaterial, 1);
  let dots = mesh(main, dotMaterial, 1, 1, dotGeometry);
  /** The per-bar meshes, which grow, write and count together. */
  const bars = () => [rims, bodies, wicks, volumes, ticks, columns, fats, dots];
  /** A style's own lines and fills over the closes or its strokes (HLC area, Baseline, Kagi, point & figure), rebuilt whole. */
  let styleParts: { node: Object3D; drop(): void }[] = [];
  /** Volume candles: the tallest volume, which a body's width is a share of. */
  let most = 1;
  /** HLC area's high and low bands, then its high, low and close lines. */
  let hlc: [Mesh, Mesh, LineSegments2, LineSegments2, LineSegments2] | null = null;
  /** Baseline's fills, its two-toned line and dotted base: built with the style, placed again on each view, whose base moves. */
  let baseline: { top: Mesh; bottom: Mesh; above: LineSegments2; under: LineSegments2; base: LineSegments2 } | null = null;

  // The last close, dashed across the plot in a neutral grey: the price line, 3px on and 3 off; its tag carries the bar's colour.
  const lastLine = emptyLine(flat(new Line2NodeMaterial({ dashed: true, linewidth: 1, worldUnits: false })));
  lastLine.frustumCulled = false;
  lastLine.renderOrder = 1;
  over.add(lastLine);

  let candles: Candle[] = [];
  let style: Style = "candles";
  let strokes: Strokes | undefined;
  /** Kagi's two strokes, whose width follows the bar spacing. */
  let kagi: Line2NodeMaterial[] = [];
  let last: number | null = null;
  let objects: DrawnObject[] = [];
  let series: Series[] = [];
  /** The band's column and served colour per bar. */
  let band: (number | null)[] | null = null;
  let bandColours: (string | null)[] = [];
  /** Each served band colour's tones, made once. */
  const bandTones = new Map<string, Color>();
  /** Per bar, the colour the last shown barcolor gives its candle (the last call wins), null its own. */
  let barTints: (string | null)[] = [];
  const tintTones = new Map<string, Color>();
  /** Each series' line or columns, levels and fills; `dashes` the levels and price lines, each its dash in px, sized per view; `valued` each series' line or one colour's columns by its place, null where it draws neither, "whole" where only a rebuild redraws it (row colours, marks, fills, dashes, a price line). */
  let lines: { node: Object3D; drop(): void }[] = [];
  let valued: (LineSegments2 | InstancedMesh | "whole" | null)[] = [];
  let dashes: { made: LineSegments2; dash: [number, number] }[] = [];
  /** The script lines and plots drawn dashed or dotted, each segment's length rewritten in screen px per view; a `chained` one's dash runs on along a run of joined segments. */
  let scriptDashes: { made: LineSegments2; pairs: number[][]; at: "volume" | "price" | number; dash: [number, number]; chained?: true }[] = [];
  let compares: CompareLine[] = [];
  let compared: LineSegments2[] = [];
  let parts: { node: Object3D; drop(): void }[] = [];
  /** The window `parts` were built for (`objectsStand`). */
  let built: ViewWindow | null = null;
  let origin = 0;
  /** The live tail's own volume, which scales the band until a reread brings the binding's. */
  let tailV = 0;
  let view: View = { i0: 0, i1: 1, p0: 0, p1: 1, priceTop: 0, priceH: 1, strips: [] };
  let plotW = 1;
  let dpr = 1;
  /** The drawing buffer in three's units, CSS px at `dpr`: half a device px over each side, so its floor is the buffer. */
  let buffer = { w: 1, h: 1 };
  /** Whether the marks have been set: a draw before them has no geometry to validate a program against. */
  let marked = false;
  /** Draw one more frame after the next. */
  let twice = false;
  const frames = pace(paint);
  const touch = frames.touch;

  /** Everything here is 2D: depth would only decide what the order already does. */
  function flat<T extends { depthTest: boolean; depthWrite: boolean }>(material: T): T {
    material.depthTest = false;
    material.depthWrite = false;
    return material;
  }

  function mesh(host: Object3D, material: MeshBasicNodeMaterial, capacity: number, order = 0, shape: BufferGeometry = geometry): InstancedMesh {
    // three's constructor writes the identity into every instance, a pass over the whole capacity; no instance is drawn
    // before `write` places it.
    const made = new InstancedMesh(shape, material, 1);
    made.instanceMatrix = new InstancedBufferAttribute(new Float32Array(Math.max(capacity, 1) * 16), 16);
    made.frustumCulled = false;
    made.renderOrder = order;
    made.count = 0;
    host.add(made);
    return made;
  }

  function grow(count: number): void {
    if (count <= bodies.instanceMatrix.count) return;
    // Room for the bars and the slack, doubling past that so a live tail regrows rarely; the first sizing is exact, not
    // the next power of two (32,500 bars would be 65,536 instances to allocate and upload on each mesh).
    const capacity = Math.max(2 * bodies.instanceMatrix.count, count + SLACK);
    for (const old of bars()) {
      old.removeFromParent();
      old.dispose();
    }
    rims = mesh(main, rimMaterial, capacity, -0.5, rowGeometry);
    bodies = mesh(main, bodyMaterial, capacity, 0.5, rowGeometry);
    wicks = mesh(main, wickMaterial, capacity);
    volumes = mesh(volumeScene, volumeMaterial, capacity);
    volumes.visible = !footDraws(layers);
    ticks = mesh(main, tickMaterial, capacity * 2);
    columns = mesh(main, columnMaterial, capacity, -1);
    fats = mesh(main, fatMaterial, capacity);
    dots = mesh(main, dotMaterial, capacity, 1, dotGeometry);
    sizeMarks(); // the new bodies mesh starts visible; the slot decides whether it is
  }

  const matrix = new Matrix4();
  function place(target: InstancedMesh, at: number, x: number, lo: number, hi: number, shift: number, color: Color, width = 1) {
    const height = Math.max(hi - lo, 1e-6);
    // The scale and the position written in place, not through a `Matrix4` copied per bar: every matrix these meshes hold
    // is a scale with a translation, so the other entries stay the zeros they were made with.
    const m = target.instanceMatrix.array;
    const k = at * 16;
    m[k] = width;
    m[k + 5] = m[k + 10] = height;
    m[k + 12] = x;
    m[k + 13] = (lo + hi) / 2 - shift;
    m[k + 14] = 0;
    m[k + 15] = 1;
    target.setColorAt(at, color);
  }

  /**
   * Up against the open, or the previous close under Settings' "Color bars based on previous close" (Hollow candles'
   * colour always, Columns' by their own switch); a flipped axis's prices are negated.
   */
  function rising(c: Candle, at: number): boolean {
    const against = style === "hollow_candles" || (style === "columns" ? look.columnPrevClose : look.prevClose);
    const prev = against ? candles[at - 1] : undefined;
    if (!prev) return c.up ?? c.c >= c.o;
    return c.up === undefined ? c.c >= prev.c : c.c <= prev.c;
  }

  function write(c: Candle, at: number, volume = band?.[c.i] ?? 0): void {
    const up = rising(c, at);
    const bricky = BRICKS.has(style);
    const [hi, lo] = [Math.max(c.o, c.c), Math.min(c.o, c.c)];
    const tinted = barTints[c.i];
    const tinge = tinted ? (tintTones.get(tinted) ?? tintTones.set(tinted, tint(parseColour(tinted, palette).rgb)).get(tinted)!) : null;
    const t = tinge ?? (style === "high_low" ? HILO : bricky ? (up ? BRICK_UP : BRICK_DOWN) : up ? UP : DOWN);
    const color = t;
    const w = tinge ?? (style === "bars" ? (up ? BAR_UP : BAR_DOWN) : bricky || style === "high_low" ? t : up ? WICK_UP : WICK_DOWN);
    const r = tinge ?? (bricky || style === "high_low" ? t : up ? RIM_UP : RIM_DOWN);
    // A hollow candle is open while it closes over its open, whatever its colour.
    const open = style === "hollow_candles" ? c.c > c.o : !look.body;
    const fill = open ? HOLLOW : color;
    const span: [number, number] = style === "high_low" ? [c.l, c.h] : [lo, hi];
    // Only the meshes `sizeMarks` can show in this style: a style change is a `setMarks`, which writes every bar again.
    const candled = CANDLED.has(style);
    if (candled) place(rims, at, c.i, span[0], span[1], origin, r);
    if (candled || style === "high_low") place(bodies, at, c.i, span[0], span[1], origin, fill);
    if (candled || style === "bars" || style === "volume_candles" || style === "high_low") place(wicks, at, c.i, c.l, c.h, origin, w);
    if (style === "volume_candles") place(fats, at, c.i, lo, hi, origin, color, Math.max(0.15, Math.min(1, c.v / most)) * 0.8);
    if (style === "columns") place(columns, at, c.i, c.c, c.c, origin, up ? COL_UP : COL_DOWN);
    if (style === "line_markers") {
      dots.setMatrixAt(at, matrix.makeTranslation(c.i, c.c - origin, 0));
      dots.setColorAt(at, LINE);
    }
    const served = bandColours[c.i];
    const shade = served ? (bandTones.get(served) ?? bandTones.set(served, tint(parseColour(served, palette).rgb)).get(served)!) : null;
    place(volumes, at, c.i, 0, shade ? Math.max(volume, 0) : 0, 0, shade ?? GROUND);
    if (style !== "bars") return;
    // HLC bars draw no open: its tick lies under the close's.
    tick(at * 2, look.hlcBars ? c.i + 0.25 : c.i - 0.25, look.hlcBars ? c.c : c.o, w);
    tick(at * 2 + 1, c.i + 0.25, c.c, w);
  }

  /** `n` instances from `at` sent again on every candle mesh. */
  function updated(at: number, n: number): void {
    for (const target of bars()) {
      const per = target === ticks ? 2 : 1;
      sendPart(target.instanceMatrix, at * per * 16, n * per * 16);
      if (target.instanceColor) sendPart(target.instanceColor, at * per * 3, n * per * 3);
    }
  }

  /** Unscaled: the tick material sizes it in pixels. */
  function tick(at: number, x: number, price: number, color: Color): void {
    matrix.makeTranslation(x, price - origin, 0);
    ticks.setMatrixAt(at, matrix);
    ticks.setColorAt(at, color);
  }

  /** The line styles' closes from bar `from` on: a tick moves the tail, so those pairs are rewritten with it. */
  const closeDrawn = () => style === "line" || style === "line_markers" || style === "step_line" || style === "area";
  function closePairs(from = 0): number[][] {
    if (!closeDrawn()) return [];
    const closes = tailPairs(candles.slice(from).map((c) => c.c), from);
    return style === "step_line" ? stepped(closes) : closes;
  }
  /** The area's triangles under `pairs`, as `rebuildClose` lays them. */
  function areaData(pairs: number[][]): Float32Array {
    const data = new Float32Array(pairs.length * 18);
    pairs.forEach(([x0, y0, x1, y1], n) => {
      const a = y0! - origin;
      const b = y1! - origin;
      data.set([x0!, a, 0, x0!, 0, 1, x1!, b, 0, x1!, b, 0, x0!, 0, 1, x1!, 0, 1], n * 18);
    });
    return data;
  }
  function rebuildClose(): void {
    const pairs = closePairs();
    closeLine.geometry.setPositions(positions(pairs));
    closeLine.visible = pairs.length > 0;
    closeLine.material.color.copy(tint(style === "area" ? look.area : look.line));
    areaMaterial.color.copy(tint(look.area));
    const quads = style === "area" ? pairs : [];
    area.geometry.dispose();
    area.geometry = new BufferGeometry();
    area.geometry.setAttribute("position", new Float32BufferAttribute(areaData(quads), 3));
    area.visible = quads.length > 0;
  }
  /**
   * A tick or a late close at bar `at`, which moves the pairs from the one before it on: those pairs of the close series
   * and of the styles built from the candles (HLC area, Baseline) are rewritten where they are, and made again only where
   * a bar was added.
   */
  function tickClose(at: number): void {
    const from = Math.max(at - 1, 0);
    const pairs = closePairs(from);
    const line = (closeLine.geometry.attributes.instanceStart as InterleavedBufferAttribute).data;
    // Step line lays two pairs a bar, the last bar's a third.
    const before = style === "step_line" ? from * 2 : from;
    if (closeDrawn() && (!rewrite(line, positions(pairs), before * 6) || (style === "area" && !rewrite(area.geometry.getAttribute("position") as Float32BufferAttribute, areaData(pairs), from * 18)))) return rebuildClose();
    if (style === "hlc_area" && !tickHlc(from)) rebuildStyle();
    // Baseline's runs split where they cross its base, so they are laid again whole, on the meshes it has.
    if (style === "baseline") baseline ? placeBaseline() : rebuildStyle();
  }
  /** HLC area's two bands and three lines from bar `from` on, where they are; false where a bar was added and they must be made again. */
  function tickHlc(from: number): boolean {
    if (!hlc) return false;
    const [high, low, h, l, c] = hlc;
    const bands: [Mesh, number[][]][] = [[high, tailBands(candles, "h", "c", from)], [low, tailBands(candles, "c", "l", from)]];
    const lines: [LineSegments2, "h" | "l" | "c"][] = [[h, "h"], [l, "l"], [c, "c"]];
    return (
      bands.every(([mesh, quads]) => rewrite(mesh.geometry.getAttribute("position") as Float32BufferAttribute, Float32Array.from(quadData(quads)), from * 18)) &&
      lines.every(([one, key]) => rewrite((one.geometry.attributes.instanceStart as InterleavedBufferAttribute).data, positions(tailPairs(candles.slice(from).map((bar) => bar[key]), from)), from * 6))
    );
  }

  /** Step line: each close held across its bar, then a riser at the bar's edge to the next. */
  function stepped(pairs: number[][]): number[][] {
    return pairs.flatMap(([x0, y0, x1, y1]) => [
      [x0! - 0.5, y0!, x1! - 0.5, y0!],
      [x1! - 0.5, y0!, x1! - 0.5, y1!],
      ...(x1 === candles.at(-1)?.i ? [[x1! - 0.5, y1!, x1! + 0.5, y1!]] : []),
    ]);
  }

  /**
   * HLC area's three lines and two bands, Baseline's two-toned line, its fills to the base (`baselineLevel` of the
   * shown range, so it moves with the view) and its dotted base, Kagi's and point & figure's strokes.
   */
  function rebuildStyle(): void {
    for (const old of styleParts) {
      old.node.removeFromParent();
      old.drop();
    }
    styleParts = [];
    hlc = null;
    baseline = null;
    const keep = <T extends Mesh | LineSegments2>(node: T): T => {
      node.frustumCulled = false;
      main.add(node);
      styleParts.push({ node, drop: () => (node.geometry.dispose(), (node.material as { dispose(): void }).dispose()) });
      return node;
    };
    const line = (pairs: number[][], color: string, dashed = false) =>
      keep(strip(pairs, flat(new Line2NodeMaterial({ color: tint(color), linewidth: palette.stroke, worldUnits: false, dashed }))));
    const band = (quads: number[][], color: string, alpha: [number, number]) => {
      const material = flat(new MeshBasicNodeMaterial({ color: tint(color), transparent: true, side: DoubleSide }));
      material.opacityNode = mix(float(alpha[0]), float(alpha[1]), varying(positionGeometry.z));
      material.positionNode = vec3(positionLocal.x, positionLocal.y, 0);
      const made = new Mesh(quadShape(quads), material);
      made.renderOrder = -1;
      return keep(made);
    };
    if (style === "hlc_area") {
      const at = (key: "h" | "l" | "c") => segments(candles.map((c) => c[key]));
      hlc = [
        band(tailBands(candles, "h", "c", 0), look.hlcHigh, [HLC_FILL, HLC_FILL]),
        band(tailBands(candles, "c", "l", 0), look.hlcLow, [HLC_FILL, HLC_FILL]),
        line(at("h"), look.hlcHigh),
        line(at("l"), look.hlcLow),
        line(at("c"), look.hlcClose),
      ];
    }
    if (style === "baseline" && candles.length > 1) {
      baseline = {
        top: band([], look.baselineTop, BASE_FILL),
        bottom: band([], look.baselineBottom, BASE_FILL),
        above: line([], look.baselineTop),
        under: line([], look.baselineBottom),
        base: line([], palette.ink, true),
      };
      placeBaseline();
    }
    kagi = [];
    if (strokes) {
      const drawn = [line(strokes.up, look.brickUp), line(strokes.down, look.brickDown)];
      if (style === "kagi") {
        kagi = drawn.map((one) => one.material);
        sizeMarks();
      }
    }
    sizeDashes();
  }

  /** Quads `[x0, a0, b0, x1, a1, b1]` between two runs; each vertex's `z` is 0 on the first run, 1 on the second. */
  function quadData(quads: number[][]): number[] {
    const data: number[] = [];
    for (const [x0, a0, b0, x1, a1, b1] of quads)
      data.push(x0!, a0! - origin, 0, x0!, b0! - origin, 1, x1!, a1! - origin, 0, x1!, a1! - origin, 0, x0!, b0! - origin, 1, x1!, b1! - origin, 1);
    return data;
  }
  function quadShape(quads: number[][]): BufferGeometry {
    const shape = new BufferGeometry();
    shape.setAttribute("position", new Float32BufferAttribute(quadData(quads), 3));
    return shape;
  }

  /** Baseline's parts at this view's base (`baselineLevel` of the shown range): new positions, the same meshes. */
  function placeBaseline(): void {
    if (!baseline) return;
    const base = view.p0 + ((view.p1 - view.p0) * look.baselineLevel) / 100;
    const { above, under } = baselineRuns(segments(candles.map((c) => c.c)), base);
    for (const [mesh, runs] of [[baseline.top, above], [baseline.bottom, under]] as const) {
      const old = mesh.geometry;
      mesh.geometry = quadShape(runs.map(([x0, y0, x1, y1]) => [x0!, y0!, base, x1!, y1!, base]));
      old.dispose();
    }
    const span = Math.max(view.i1 - view.i0, 1e-6);
    const parts: [LineSegments2, number[][]][] = [[baseline.above, above], [baseline.under, under], [baseline.base, [[view.i0 - span, base, view.i1 + span, base]]]];
    for (const [one, pairs] of parts) {
      one.geometry.setPositions(positions(pairs));
      one.visible = pairs.length > 0;
    }
  }

  /** `[x0, y0, 0, x1, y1, 0, …]` for a `LineSegmentsGeometry`; the volume band's scale has no origin. */
  function positions(pairs: number[][], shift = origin): Float32Array {
    // Each value written in place: a six-number array per pair is 32,500 allocations a series.
    const data = new Float32Array(pairs.length * 6);
    for (let n = 0; n < pairs.length; n++) {
      const [x0, y0, x1, y1] = pairs[n]!;
      data[n * 6] = x0!;
      data[n * 6 + 1] = y0! - shift;
      data[n * 6 + 3] = x1!;
      data[n * 6 + 4] = y1! - shift;
    }
    return data;
  }

  /** `[r, g, b, r, g, b, …]` for `LineSegmentsGeometry.setColors`: each segment's one colour at both ends, as `color` is boosted. */
  function lineColours(rgbs: Color[]): Float32Array {
    const data = new Float32Array(rgbs.length * 6);
    for (let n = 0; n < rgbs.length; n++) {
      const { r, g, b } = rgbs[n]!;
      data[n * 6] = data[n * 6 + 3] = r * boost;
      data[n * 6 + 1] = data[n * 6 + 4] = g * boost;
      data[n * 6 + 2] = data[n * 6 + 5] = b * boost;
    }
    return data;
  }

  function strip(pairs: number[][], material: Line2NodeMaterial, shift = origin): LineSegments2 {
    const made = new LineSegments2(new LineSegmentsGeometry().setPositions([]), material);
    made.geometry.setPositions(positions(pairs, shift));
    made.frustumCulled = false;
    made.visible = pairs.length > 0;
    if (material.dashed) made.computeLineDistances();
    return made;
  }

  /**
   * How much world a pixel is along these segments. The two axes are index and
   * price, so a dash measured in world units is meaningless until it is scaled
   * by the segment's own slope — that is what keeps a dash the same length on a
   * level and on a steep trendline.
   */
  function worldPerPixel(pairs: number[][]): number {
    const perIndex = plotW / Math.max(view.i1 - view.i0, 1e-9);
    const perPrice = view.priceH / Math.max(view.p1 - view.p0, 1e-9);
    let world = 0;
    let pixels = 0;
    for (const [x0, y0, x1, y1] of pairs) {
      const dx = x1! - x0!;
      const dy = y1! - y0!;
      world += Math.hypot(dx, dy);
      pixels += Math.hypot(dx * perIndex, dy * perPrice);
    }
    return pixels > 0 ? world / pixels : 1;
  }

  function stroke(object: DrawnObject, pairs: number[][]): LineSegments2 {
    const material = sharp(
      flat(
        new Line2NodeMaterial({
          color: tint(object.color),
          opacity: object.opacity,
          transparent: object.opacity < 1,
          linewidth: object.width,
          worldUnits: false,
        }),
      ),
    );
    if (object.dashed) {
      material.dashed = true;
      const scale = worldPerPixel(pairs);
      material.dashSize = 6 * scale;
      material.gapSize = 4 * scale;
    }
    return strip(pairs, material);
  }

  const sceneRange = (at: "volume" | "price" | number) => sceneRangeOf(view, at, [volumeCamera.bottom, volumeCamera.top]);
  /** CSS px per price unit in `at`'s scene under the current view. */
  const perPrice = (at: "volume" | "price" | number) => perPriceOf(view, at, [volumeCamera.bottom, volumeCamera.top]);

  const colourOf = (one: Series, n: number) => one.color ?? palette.series[n % palette.series.length] ?? palette.series[0]!;

  /** A series' script drawings: lines, box borders and polylines one stroke per colour, width and dash, fills under them, arrowheads, and labels and box texts in one atlas. */
  function drawScript(one: Series, at: "volume" | "price" | number, shift: number, span: number, keep: (node: Mesh | LineSegments2) => void, parts: { node: Object3D; drop(): void }[]): void {
    const host = at === "volume" ? volumeScene : at === "price" ? scene : stripScenes[at]!;
    const perValue = typeof at === "number" ? stripPx[at]! : pxPerPrice;
    const strokes = new Map<string, { color: string; width: number; dash: [number, number] | null; pairs: number[][] }>();
    const stroked = (color: string | null, width: number, dash: [number, number] | null, pair: number[]) => {
      if (!color) return;
      const key = `${color}|${width}|${dash}`;
      (strokes.get(key) ?? strokes.set(key, { color, width, dash, pairs: [] }).get(key)!).pairs.push(pair);
    };
    const fills = new Map<string, number[]>();
    const filled = (color: string | null, triangles: number[]) => {
      if (color) fills.set(color, (fills.get(color) ?? []).concat(triangles));
    };
    const heads: { tip: [number, number]; dir: [number, number]; width: number; color: string }[] = [];
    const [, lo, hi] = sceneRange(at);
    const reach = reachOf(lo, hi);
    if (one.lines?.some(upright)) reaches.set(one, reach);
    for (const line of one.lines ?? []) {
      stroked(line.color, line.width, dashOf(line.style), extendedEnds(line, line.extend, span, reach));
      const [dx, dy] = [line.i2 - line.i1, line.y2 - line.y1];
      if (line.style === "arrow_right" || line.style === "arrow_both") heads.push({ tip: [line.i2, line.y2], dir: [dx, dy], width: line.width, color: line.color });
      if (line.style === "arrow_left" || line.style === "arrow_both") heads.push({ tip: [line.i1, line.y1], dir: [-dx, -dy], width: line.width, color: line.color });
    }
    const pictures = atlas();
    for (const box of one.boxes ?? []) {
      const [l, r] = [box.extend === "left" || box.extend === "both" ? -span : box.i1, box.extend === "right" || box.extend === "both" ? 2 * span : box.i2];
      filled(box.bg, [l, box.bottom, r, box.bottom, r, box.top, l, box.bottom, r, box.top, l, box.top]);
      const dash = LINE_DASH[box.border_style];
      for (const pair of [[l, box.top, r, box.top], [r, box.top, r, box.bottom], [r, box.bottom, l, box.bottom], [l, box.bottom, l, box.top]]) stroked(box.border_color, box.border_width, dash, pair);
      if (box.text !== "") {
        // An extended box's auto text fits, and anchors on, the part of the box in view.
        const shown = box.text_size === "auto" && box.extend !== "none" ? seenBox(box) : box;
        const text = measure(box.text, box.text_size === "auto" ? 0 : BOX_PX[box.text_size], box.text_size === "auto" ? [(shown.i2 - shown.i1) * (plotW / Math.max(view.i1 - view.i0, 1e-9)), (box.top - box.bottom) * perPrice(at)] : undefined);
        const frame = boxTextFrame(box.text_halign, box.text_valign, text);
        const [i, y] = boxTextAt(shown);
        pictures.add(frame, [i, y - shift], (ctx) => paintText(ctx, text, frame.text, box.text_color, box.text_halign));
      }
    }
    for (const line of one.polylines ?? []) {
      const points = line.curved ? curveThrough(line.points, line.closed) : line.points;
      const ends = line.closed ? points.length : points.length - 1;
      for (let k = 0; k < ends; k++) stroked(line.line_color, line.line_width, LINE_DASH[line.line_style], [...points[k]!, ...points[(k + 1) % points.length]!]);
      if (line.fill_color) {
        const triangles = ShapeUtils.triangulateShape(points.map(([i, y]) => new Vector2(i, y)), []);
        filled(line.fill_color, triangles.flatMap((tri) => tri.flatMap((k) => points[k]!)));
      }
    }
    for (const label of one.labels ?? []) addLabel(pictures, label, at, shift);
    for (const [color, points] of fills) {
      const { rgb, alpha } = hued(color);
      const data: number[] = [];
      for (let k = 0; k < points.length; k += 2) data.push(points[k]!, points[k + 1]! - shift, 0);
      const shape = new BufferGeometry();
      shape.setAttribute("position", new Float32BufferAttribute(data, 3));
      const made = new Mesh(shape, cached(`fill|${rgbKey(rgb)}|${alpha}`, () => flat(new MeshBasicNodeMaterial({ color: rgb, transparent: alpha < 1, opacity: alpha, side: DoubleSide }))));
      made.renderOrder = -1;
      keep(made);
    }
    for (const { color, width, dash, pairs } of strokes.values()) {
      const { rgb, alpha } = hued(color);
      const material = cached(`stroke|${rgbKey(rgb)}|${alpha}|${width}|${dash}`, () => flat(new Line2NodeMaterial({ color: rgb, linewidth: width * palette.stroke, worldUnits: false, dashed: dash !== null, ...(alpha < 1 ? { transparent: true, opacity: alpha } : {}) })));
      const made = strip(pairs, material, shift);
      keep(made);
      if (dash) scriptDashes.push({ made, pairs, at, dash });
    }
    if (heads.length > 0) {
      // A head 6 CSS px long and 3 a side at width 1, two and one more per width step.
      const [position, tip, dir, colour]: number[][] = [[], [], [], []];
      for (const head of heads) {
        const [long, half] = [4 + 2 * head.width, 2 + head.width];
        position.push(0, 0, 0, -long, half, 0, -long, -half, 0);
        const { rgb } = hued(head.color);
        for (let n = 0; n < 3; n++) tip.push(head.tip[0], head.tip[1] - shift), dir.push(...head.dir), colour.push(rgb.r, rgb.g, rgb.b);
      }
      const shape = new BufferGeometry();
      shape.setAttribute("position", new Float32BufferAttribute(position, 3));
      shape.setAttribute("tip", new Float32BufferAttribute(tip, 2));
      shape.setAttribute("dir", new Float32BufferAttribute(dir, 2));
      shape.setAttribute("colour", new Float32BufferAttribute(colour, 3));
      const made = new Mesh(shape, headMaterial(perValue));
      made.frustumCulled = false;
      made.renderOrder = 1;
      host.add(made);
      parts.push({ node: made, drop: () => shape.dispose() });
    }
    for (const sprites of pictures.build(perValue)) {
      sprites.frustumCulled = false;
      host.add(sprites);
      const material = sprites.material as MeshBasicNodeMaterial;
      parts.push({ node: sprites, drop: () => (sprites.geometry.dispose(), material.map?.dispose(), material.dispose()) });
    }
  }

  /** The view's extents an `auto` box text is fitted to: it is refitted when they change. */
  const fitKey = () => [plotW, view.i1 - view.i0, view.priceH, view.p1 - view.p0, ...view.strips.map((one) => `${one.h}:${one.p1 - one.p0}`)].join();
  let fitted = "";
  /** An extended box's auto text follows the part of the box in view: refitted when the view moves. */
  const seenKey = () => `${view.i0},${view.i1}`;
  let seen = "";
  const upright = (line: DrawnLine) => line.extend !== "none" && line.i1 === line.i2;
  const trackedBox = (box: DrawnBox) => box.text !== "" && box.text_size === "auto" && box.extend !== "none";
  /** A box as far as the view shows it where it is extended. */
  const seenBox = (box: DrawnBox) => {
    const [lo, hi] = [box.extend === "left" || box.extend === "both" ? view.i0 : box.i1, box.extend === "right" || box.extend === "both" ? view.i1 : box.i2];
    return { ...box, i1: lo, i2: Math.max(lo, hi) };
  };
  /** The value range each series' upright extended lines were drawn to, which the view must stay inside. */
  let reaches = new Map<Series, [number, number]>();
  const outOfReach = () =>
    series.some((one) => {
      const reach = reaches.get(one);
      if (!reach) return false;
      const [, p0, p1] = sceneRange(sceneOf(one));
      return Math.min(p0, p1) < reach[0] || Math.max(p0, p1) > reach[1];
    });

  /**
   * The series' materials by what makes one differ (colour, alpha, width, dash), kept across rebuilds: a rebuild takes those it
   * draws again from the last, and disposes the rest after, so a push redraws without compiling a material per colour.
   */
  let materials = new Map<string, Material>();
  let carried = new Map<string, Material>();
  const cached = <T extends Material>(key: string, make: () => T): T => {
    let one = materials.get(key) as T | undefined;
    if (!one) materials.set(key, (one = (carried.get(key) as T | undefined) ?? make()));
    return one;
  };
  const rgbKey = (c: Color) => `${c.r},${c.g},${c.b}`;

  function rebuildSeries(): void {
    fitted = fitKey();
    seen = seenKey();
    reaches = new Map();
    for (const old of lines) {
      old.node.removeFromParent();
      old.drop();
    }
    carried = materials;
    materials = new Map();
    canvas.dataset.seriesBuilt = String(Number(canvas.dataset.seriesBuilt ?? 0) + 1);
    strips(Math.max(0, ...series.map((one) => one.strip + 1)));
    const span = Math.max(1, ...series.map((one) => one.values.length));
    const parts: { node: Object3D; drop(): void }[] = [];
    dashes = [];
    valued = series.map(() => null);
    scriptDashes = [];
    series.forEach((one, n) => {
      const at = sceneOf(one);
      const host = at === "volume" ? volumeScene : at === "price" ? scene : stripScenes[at]!;
      const shift = at === "volume" ? 0 : origin;
      // Materials are `cached`'s, never a mesh's to dispose; an instanced mesh's geometry is shared.
      const keep = (node: Mesh | LineSegments2 | InstancedMesh) => {
        node.frustumCulled = false;
        host.add(node);
        parts.push({ node, drop: () => (node instanceof InstancedMesh ? node.dispose() : node.geometry.dispose()) });
      };
      // A script's drawings are its binding's, drawn whether or not its plot is: one stroke per colour, width and dash.
      drawScript(one, at, shift, span, keep, parts);
      // The band's histogram is the volume columns, not a line; a barcolor draws in the candles.
      if (one.hidden || one === bandOf(series) || one.style === "barcolor") return;
      const colour = colourOf(one, n);
      for (const fill of one.fills ?? []) {
        const [lo, hi] = fill.between ?? [0, 0];
        const groups = fill.between
          ? [{ color: fill.color, points: [-span, lo, -span, hi, 2 * span, lo, 2 * span, lo, -span, hi, 2 * span, hi] }]
          : fill.to
            ? quads(one.values, fill.to, fill.colors ?? one.values.map(() => fill.color))
            : [];
        for (const { color, points } of groups) {
          const { rgb, alpha } = hued(color);
          const data: number[] = [];
          for (let k = 0; k < points.length; k += 2) data.push(points[k]!, points[k + 1]! - shift, 0);
          const shape = new BufferGeometry();
          shape.setAttribute("position", new Float32BufferAttribute(data, 3));
          const opacity = fill.alpha * alpha;
          const made = new Mesh(shape, cached(`fill|${rgbKey(rgb)}|${opacity}`, () => flat(new MeshBasicNodeMaterial({ color: rgb, transparent: true, opacity, side: DoubleSide }))));
          made.renderOrder = -1;
          keep(made);
        }
      }
      const across = (value: number, color: string, dash: [number, number] | null) => {
        const { rgb, alpha } = hued(color);
        const material = cached(`across|${rgbKey(rgb)}|${alpha}|${dash}`, () => sharp(flat(new Line2NodeMaterial({ color: rgb, linewidth: 1, worldUnits: false, dashed: dash !== null, ...(alpha < 1 ? { transparent: true, opacity: alpha } : {}) }))));
        const made = strip([[-span, value, 2 * span, value]], material, shift);
        keep(made);
        if (dash) dashes.push({ made, dash });
      };
      for (const level of one.levels ?? []) across(level.value, level.color, LEVEL_DASH[level.line ?? "solid"]);
      const lastValue = one.values.findLast((v) => v !== null && v !== undefined);
      if (one.priceLine && lastValue != null) across(lastValue, colour, PRICE_DASH);
      const perValue = typeof at === "number" ? stripPx[at]! : pxPerPrice;
      const rowColours = () => one.values.map((v, i) => (v == null ? null : one.colors ? (one.colors[i] ?? null) : colour));
      if (one.style === "bgcolor") {
        for (const { color, rows } of byColour(rowColours())) {
          const { rgb, alpha } = hued(color);
          const own = cached(`bg|${at}|${alpha}`, () => backdrop(alpha, typeof at === "number" ? stripEnds[at]! : [floor, viewTop]));
          const made = new InstancedMesh(geometry, own, rows.length);
          made.renderOrder = -2;
          rows.forEach((i, k) => place(made, k, i, 0, 1, 0, rgb));
          if (at === "price") {
            made.frustumCulled = false;
            backScene.add(made);
            parts.push({ node: made, drop: () => made.dispose() });
          } else keep(made);
        }
        valued[n] = "whole";
        return;
      }
      if (one.style === "char" && one.glyph) {
        for (const { color, rows } of byColour(rowColours())) {
          const { rgb, alpha } = hued(color);
          const glyph = one.glyph;
          const own = cached(`glyph|${at}|${glyph.char}|${glyph.at}|${alpha}`, () => glyphMaterial(glyph, perValue, alpha));
          const made = new InstancedMesh(geometry, own, rows.length);
          made.renderOrder = 1;
          rows.forEach((i, k) => {
            made.setMatrixAt(k, matrix.makeTranslation(i, one.values[i]! - shift, 0));
            made.setColorAt(k, rgb);
          });
          keep(made);
        }
        valued[n] = "whole";
        return;
      }
      if (one.style === "marker" && one.mark) {
        // The plotshape at `location.abovebar`/`belowbar`: on its bar's high or low on the price, at its value in a strip.
        const shape = new BufferGeometry();
        shape.setAttribute("position", new Float32BufferAttribute(markShape(one.mark), 3));
        for (const { color, rows } of byColour(rowColours())) {
          const { rgb } = hued(color);
          const made = new InstancedMesh(shape, arrowMaterial(perValue), rows.length);
          made.renderOrder = 1;
          rows.forEach((i, k) => {
            const bar = at === "price" && candles[i]?.i === i ? candles[i] : undefined;
            const anchor = bar ? (one.mark!.at === "above" ? bar.h : bar.l) : one.values[i]!;
            made.setMatrixAt(k, matrix.makeTranslation(i, anchor - shift, 0));
            made.setColorAt(k, rgb);
          });
          keep(made);
        }
        parts.push({ node: new Group(), drop: () => shape.dispose() });
        valued[n] = "whole";
        return;
      }
      if (one.style === "arrow") {
        // An up arrow sits under its bar's low, a down one over its high; in a strip, off zero.
        const lengths = arrowLengths(one.values, (i) => at !== "price" || candles[i]?.i === i);
        const keyed = rowColours().map((c, i) => (c === null || lengths[i] == null ? null : `${lengths[i]! > 0 ? "u" : "d"}${c}`));
        for (const { color: key, rows } of byColour(keyed)) {
          const up = key[0] === "u";
          const made = new InstancedMesh(up ? arrowUp : arrowDown, arrowMaterial(perValue), rows.length);
          made.renderOrder = 1;
          rows.forEach((i, k) => {
            const bar = at === "price" && candles[i]?.i === i ? candles[i] : undefined;
            const anchor = bar ? (up ? bar.l : bar.h) : 0;
            made.setMatrixAt(k, matrix.makeScale(1, 1, Math.abs(lengths[i]!)).setPosition(i, anchor - shift, 0));
            made.setColorAt(k, hued(key.slice(1)).rgb);
          });
          keep(made);
        }
        valued[n] = "whole";
        return;
      }
      if (one.ohlc) {
        const [o, h, l, c] = one.ohlc;
        const colours = o.map((_, i) => (o[i] == null || h[i] == null || l[i] == null || c[i] == null ? null : one.colors ? (one.colors[i] ?? null) : colour));
        for (const { color, rows } of byColour(colours)) {
          const { rgb } = hued(color);
          const wick = new InstancedMesh(geometry, wickMaterial, rows.length);
          rows.forEach((i, k) => place(wick, k, i, l[i]!, h[i]!, shift, rgb));
          keep(wick);
          if (one.style === "candle") {
            const body = new InstancedMesh(geometry, plotBodyMaterial, rows.length);
            rows.forEach((i, k) => place(body, k, i, Math.min(o[i]!, c[i]!), Math.max(o[i]!, c[i]!), shift, rgb));
            keep(body);
            continue;
          }
          const ticks = new InstancedMesh(geometry, sideTick(perValue), rows.length * 2);
          rows.forEach((i, k) => {
            ticks.setMatrixAt(2 * k, matrix.makeTranslation(i, o[i]! - shift, -1));
            ticks.setColorAt(2 * k, rgb);
            ticks.setMatrixAt(2 * k + 1, matrix.makeTranslation(i, c[i]! - shift, 1));
            ticks.setColorAt(2 * k + 1, rgb);
          });
          keep(ticks);
        }
        valued[n] = "whole";
        return;
      }
      if (one.kind === "histogram") {
        // A bar per row from zero, one mesh per colour: Columns tile their slot less the gap, a histogram is w strokes wide.
        const colours = one.values.map((v, i) => (v == null ? null : one.colors ? (one.colors[i] ?? null) : colour));
        // One colour's columns are every valued bar's, in order: a tick rewrites its last in place.
        valued[n] = "whole";
        for (const { color, rows } of byColour(colours)) {
          const { rgb, alpha } = hued(color);
          const own = alpha < 1 ? cached(`hist|${one.style}|${one.width}|${alpha}`, () => (one.style === "histogram" ? shaped(thinOf(one.width).px, { transparent: true, opacity: alpha }) : shaped(wickPx, { transparent: true, opacity: alpha }, { tiled: true }))) : undefined;
          const made = new InstancedMesh(geometry, own ?? (one.style === "histogram" ? thinOf(one.width).material : histogramMaterial), rows.length);
          rows.forEach((i, k) => place(made, k, i, Math.min(0, one.values[i]!), Math.max(0, one.values[i]!), shift, rgb));
          keep(made);
          if (!one.colors) valued[n] = made;
        }
        return;
      }
      if (one.style === "circles" || one.style === "cross" || one.style === "step_diamonds") {
        // A mark per value, one mesh per colour, at every zoom: unlike Line with markers' dots, they never hide. A diamond is a
        // circle's size in its own shape.
        const markStyle = one.style === "cross" ? "cross" : "circles";
        for (const { color, rows } of byColour(rowColours())) {
          const { rgb, alpha } = hued(color);
          const key = `${at}|${markStyle}|${one.width}`;
          const top = typeof at === "number" ? stripEnds[at]![1] : viewTop;
          const own = alpha < 1 ? cached(`${key}|${alpha}`, () => markMaterial(markStyle, one.width, perValue, top, { transparent: true, opacity: alpha })) : undefined;
          const shared = own ?? markMaterials.get(key) ?? markMaterials.set(key, markMaterial(markStyle, one.width, perValue, top)).get(key)!;
          const made = new InstancedMesh(one.style === "cross" ? crossGeometry : one.style === "step_diamonds" ? diamondGeometry : dotGeometry, shared, rows.length);
          made.renderOrder = 1;
          rows.forEach((i, k) => {
            made.setMatrixAt(k, matrix.makeTranslation(i, one.values[i]! - shift, 0));
            made.setColorAt(k, rgb);
          });
          keep(made);
        }
        valued[n] = "whole";
        if (one.style !== "step_diamonds") return;
      }
      // 1 CSS px a width step, not `--stroke`, so the line lands on whole device pixels (`sharp`).
      const all = pathOf(one.values, one.style, !!one.bridge);
      const dash = LINE_DASH[one.line ?? "solid"];
      // A row's colour is its segment's own instance (vertex) colour: one stroke and one fill per alpha, whatever the colours.
      const hues = new Map<string, ReturnType<typeof hued>>();
      const hue = (word: string) => hues.get(word) ?? hues.set(word, hued(word)).get(word)!;
      const runs = one.colors ? colouredPairs(all, one.colors) : null;
      const plain = hued(colour);
      const groups: { pairs: number[][]; alpha: number; rgbs: Color[] | null }[] = runs
        ? byColour(runs.colors.map((word) => String(hue(word).alpha))).map(({ rows }) => ({
            pairs: rows.map((k) => runs.pairs[k]!),
            alpha: hue(runs.colors[rows[0]!]!).alpha,
            rgbs: rows.map((k) => hue(runs.colors[k]!).rgb),
          }))
        : [{ pairs: all, alpha: plain.alpha, rgbs: null }];
      for (const { pairs, alpha, rgbs } of groups) {
        if (one.style === "area" || one.style === "area_breaks") {
          const parts = rgbs ? pairs.map((pair) => areaOf([pair])) : [areaOf(pairs)];
          const data: number[] = [];
          const shades: number[] = [];
          parts.forEach((part, k) => {
            for (let j = 0; j < part.length; j += 2) {
              data.push(part[j]!, part[j + 1]! - shift, 0);
              if (rgbs) shades.push(rgbs[k]!.r, rgbs[k]!.g, rgbs[k]!.b);
            }
          });
          const shape = new BufferGeometry();
          shape.setAttribute("position", new Float32BufferAttribute(data, 3));
          if (rgbs) shape.setAttribute("color", new Float32BufferAttribute(shades, 3));
          const filled = { transparent: alpha < 1, opacity: alpha, side: DoubleSide };
          const made = new Mesh(shape, rgbs ? cached(`area|each|${alpha}`, () => flat(new MeshBasicNodeMaterial({ ...filled, vertexColors: true }))) : cached(`area|${rgbKey(plain.rgb)}|${alpha}`, () => flat(new MeshBasicNodeMaterial({ ...filled, color: plain.rgb }))));
          made.renderOrder = -1;
          keep(made);
        }
        const stroked = { linewidth: one.width, worldUnits: false, dashed: dash !== null, ...(alpha < 1 ? { transparent: true, opacity: alpha } : {}) };
        const material = rgbs
          ? cached(`line|each|${alpha}|${one.width}|${dash}`, () => sharp(flat(new Line2NodeMaterial({ ...stroked, vertexColors: true }))))
          : cached(`line|${rgbKey(plain.rgb)}|${alpha}|${one.width}|${dash}`, () => sharp(flat(new Line2NodeMaterial({ ...stroked, color: plain.rgb.clone().multiplyScalar(boost) }))));
        const made = strip(pairs, material, shift);
        if (rgbs) made.geometry.setColors(lineColours(rgbs));
        made.userData.alpha = alpha;
        keep(made);
        if (dash && pairs.length > 0) scriptDashes.push({ made, pairs, at, dash, chained: true });
        const simple = !dash && groups.length === 1 && (one.style === "line" || one.style === "line_breaks" || one.style === "step" || one.style === "step_breaks");
        valued[n] ??= simple ? made : "whole";
      }
      valued[n] ??= "whole";
    });
    lines = parts;
    for (const [key, one] of carried) if (!materials.has(key)) one.dispose();
    carried = new Map();
    sizeDashes();
  }

  /**
   * `next`'s values from each series' `tails` bar on, written where `series` drew them: a line's last pairs, a one-colour
   * histogram's last columns, the band's last bars' volume columns. False where a line's pairs or a histogram's columns
   * would change in number, a fill or a price line follows the values, or the series draws in parts (row colours, marks,
   * an area, a dash): the caller then rebuilds every series.
   */
  function retail(next: Series[], tails: number[]): boolean {
    const was = series;
    series = next;
    placeBand();
    // The candles from the first bar the band's columns or the barcolor's tints moved are written again.
    const [bars, tinting] = [bandOf(next), tintingOf(next)];
    const from = Math.min(band && bars ? tails[next.indexOf(bars)]! : Infinity, tinting ? tails[next.indexOf(tinting)]! : Infinity);
    let lo = candles.length;
    while (lo > 0 && candles[lo - 1]!.i >= from) lo--;
    for (let at = lo; at < candles.length; at++) write(candles[at]!, at);
    if (lo < candles.length) {
      updated(lo, candles.length - lo);
      if (tinting) twice = true;
    }
    return next.every((one, n) => {
      const [from, made, old] = [tails[n]!, valued[n], was[n]!.values];
      if (!made || from >= one.values.length) return true;
      if (made === "whole" || one.priceLine || one.fills?.some((fill) => fill.to)) return false;
      const shift = sceneOf(one) === "volume" ? 0 : origin;
      if (made instanceof InstancedMesh) {
        // The columns from `from` on, one per valued bar, are the mesh's last.
        let base = made.count;
        for (let i = from; i < one.values.length; i++) {
          if ((old[i] == null) !== (one.values[i] == null)) return false;
          if (old[i] != null) base--;
        }
        const { rgb } = hued(colourOf(one, n));
        let k = base;
        for (let i = from; i < one.values.length; i++) {
          const v = one.values[i];
          if (v != null) place(made, k++, i, Math.min(0, v), Math.max(0, v), shift, rgb);
        }
        if (k === base) return true;
        sendPart(made.instanceMatrix, base * 16, (k - base) * 16);
        sendPart(made.instanceColor!, base * 3, (k - base) * 3);
        return true;
      }
      // The pairs ending at or after `from`, the line's last, off the bar before it (a joined line's last value before it):
      // rewritten in place where as many.
      let s = Math.max(0, from - 1);
      if (joins(one.style, !!one.bridge)) while (s > 0 && one.values[s] == null) s--;
      const tail = (values: (number | null)[], colors: (string | null)[] | undefined) => {
        const pairs = pathOf(values.slice(s), one.style, !!one.bridge).map(([x0, y0, x1, y1]) => [x0! + s, y0!, x1! + s, y1!]);
        return colors ? colouredPairs(pairs, colors) : { pairs, colors: [] };
      };
      const [fresh, before] = [tail(one.values, one.colors), tail(old, was[n]!.colors)];
      if (fresh.pairs.length !== before.pairs.length) return false;
      if (fresh.pairs.length === 0) return true;
      // A colour of another alpha is another stroke.
      if (fresh.colors.some((word) => hued(word).alpha !== made.userData.alpha)) return false;
      const data = (made.geometry.attributes.instanceStart as InterleavedBufferAttribute).data;
      const base = data.count - fresh.pairs.length;
      data.array.set(positions(fresh.pairs, shift), base * 6);
      sendPart(data, base * 6, fresh.pairs.length * 6);
      if (one.colors) {
        const shades = (made.geometry.attributes.instanceColorStart as InterleavedBufferAttribute).data;
        shades.array.set(lineColours(fresh.colors.map((word) => hued(word).rgb)), base * 6);
        sendPart(shades, base * 6, fresh.pairs.length * 6);
      }
      return true;
    });
  }

  /**
   * A level's and a price line's dash in px at any zoom; Baseline's base 1 on, 3 off. A script line's or plot's dash is in screen
   * px whatever its slope: each segment's length is rewritten in px off its scene's scale, a script line's each starting on a
   * dash, a plot's running on along its run.
   */
  function sizeDashes(): void {
    const perPixel = Math.max(view.i1 - view.i0, 1e-6) / Math.max(plotW, 1);
    for (const { made, pairs, at, dash, chained } of scriptDashes) {
      const perValue = perPrice(at);
      const distances = (made.geometry.getAttribute("instanceDistanceStart") as unknown as { data: { array: Float32Array; needsUpdate: boolean } }).data;
      distances.array.set(dashRuns(pairs, perPixel, perValue, chained));
      distances.needsUpdate = true;
      made.material.dashSize = dash[0];
      made.material.gapSize = dash[1];
    }
    if (baseline) {
      baseline.base.computeLineDistances();
      baseline.base.material.dashSize = perPixel;
      baseline.base.material.gapSize = 3 * perPixel;
    }
    for (const { made, dash } of dashes) {
      made.material.dashSize = dash[0] * perPixel;
      made.material.gapSize = dash[1] * perPixel;
    }
  }

  function rebuildCompare(): void {
    for (const old of compared) {
      old.removeFromParent();
      old.geometry.dispose();
      old.material.dispose();
    }
    compared = compares.map((one) => {
      const made = strip(
        segments(one.values),
        flat(new Line2NodeMaterial({ color: tint(one.color), linewidth: palette.stroke, worldUnits: false })),
      );
      scene.add(made);
      return made;
    });
  }

  /** A filled box over bars `i0`–`i1` and prices `p0`–`p1`. */
  function fillBox(i0: number, i1: number, p0: number, p1: number, color: string, opacity: number): void {
    const fill = new Mesh(geometry, flat(new MeshBasicNodeMaterial({ color: tint(color), transparent: true, opacity })));
    fill.scale.set(Math.max(i1 - i0, 1e-6), Math.max(p1 - p0, 1e-6), 1);
    fill.position.set((i0 + i1) / 2, (p0 + p1) / 2 - origin, 0);
    fill.frustumCulled = false;
    top.add(fill);
    // The plane is shared with the instanced meshes: the material is this
    // box's own, the geometry is not.
    parts.push({ node: fill, drop: () => (fill.material as MeshBasicNodeMaterial).dispose() });
  }

  /** A filled polygon over index–price points, concave ones (an arrow, a polyline) cut into triangles. */
  function fillPolygon(pts: { i: number; price: number }[], color: string, opacity: number): void {
    const data: number[] = [];
    for (const tri of ShapeUtils.triangulateShape(pts.map((p) => new Vector2(p.i, p.price - origin)), []))
      for (const k of tri) data.push(pts[k]!.i, pts[k]!.price - origin, 0);
    const shape = new BufferGeometry();
    shape.setAttribute("position", new Float32BufferAttribute(data, 3));
    const fill = new Mesh(shape, flat(new MeshBasicNodeMaterial({ color: tint(color), transparent: true, opacity, side: DoubleSide })));
    fill.frustumCulled = false;
    top.add(fill);
    parts.push({
      node: fill,
      drop: () => {
        shape.dispose();
        (fill.material as MeshBasicNodeMaterial).dispose();
      },
    });
  }

  /** A shape's fills under its lines, one stroke per colour and dash, in the object's own where the shape names none. */
  function drawShape(object: DrawnObject, shape: Shape): void {
    for (const fill of shape.fills) fillPolygon(fill.pts, fill.color ?? object.color, fill.alpha * object.opacity);
    const strokes = new Map<string, { color: string; dashed: boolean; width: number; opacity: number; pairs: number[][] }>();
    for (const seg of shape.segs) {
      const color = seg.color ?? object.color;
      const dashed = seg.dashed ?? object.dashed;
      const [width, opacity] = [seg.width ?? object.width, (seg.alpha ?? 1) * object.opacity];
      const key = `${color}|${dashed}|${width}|${opacity}`;
      const one = strokes.get(key) ?? strokes.set(key, { color, dashed, width, opacity, pairs: [] }).get(key)!;
      one.pairs.push([seg.a.i, seg.a.price, seg.b.i, seg.b.price]);
    }
    for (const { pairs, ...look } of strokes.values()) add(stroke({ ...object, ...look }, pairs));
  }

  /** Objects span the visible window a span past each side, so they are rebuilt when the view leaves that or rescales. */
  function rebuildObjects(): void {
    built = { i0: view.i0, i1: view.i1, p0: view.p0, p1: view.p1, priceH: view.priceH };
    for (const old of parts) {
      top.remove(old.node);
      old.drop();
    }
    parts = [];
    const span = Math.max(view.i1 - view.i0, 1e-6);
    const left = view.i0 - span;
    const right = view.i1 + span;
    for (const object of objects) {
      if (object.kind === "horizontal") {
        add(stroke(object, [[left, object.price, right, object.price]]));
        continue;
      }
      if (object.kind === "vertical") {
        const pad = view.p1 - view.p0;
        add(stroke(object, [[object.i, view.p0 - pad, object.i, view.p1 + pad]]));
        continue;
      }
      if (object.kind === "trendline") {
        const [a, b] = object.a.i <= object.b.i ? [object.a, object.b] : [object.b, object.a];
        const slope = (b.price - a.price) / Math.max(b.i - a.i, 1e-9);
        const from = object.extendLeft ? { i: left, price: a.price + slope * (left - a.i) } : a;
        const to = object.extendRight ? { i: right, price: b.price + slope * (right - b.i) } : b;
        add(stroke(object, [[from.i, from.price, to.i, to.price]]));
        continue;
      }
      const pad = view.p1 - view.p0;
      const edge = { i0: left, i1: right, p0: view.p0 - pad, p1: view.p1 + pad, px: plotW / span, py: view.priceH / Math.max(view.p1 - view.p0, 1e-9) };
      const hues = huesFor(object.color, palette);
      if (object.kind === "fib") {
        drawShape(object, fibShape(object, edge, hues.level));
        continue;
      }
      if (object.kind === "drawing") {
        drawShape(object, shapeOf(object, edge, hues));
        continue;
      }
      // A text is the label layer's alone.
      if (object.kind === "text") continue;
      if (object.kind === "position") {
        const [i0, i1, e] = [object.entry.i, object.end, object.entry.price];
        fillBox(i0, i1, Math.min(e, object.target), Math.max(e, object.target), palette.up, ZONE_FILL * object.opacity);
        fillBox(i0, i1, Math.min(e, object.stop), Math.max(e, object.stop), palette.down, ZONE_FILL * object.opacity);
        add(stroke(object, [[i0, e, i1, e]]));
        continue;
      }
      const i0 = Math.min(object.a.i, object.b.i);
      const i1 = Math.max(object.a.i, object.b.i);
      const p0 = Math.min(object.a.price, object.b.price);
      const p1 = Math.max(object.a.price, object.b.price);
      fillBox(i0, i1, p0, p1, object.color, RECT_FILL * object.opacity);
      add(
        stroke(object, [
          [i0, p0, i1, p0],
          [i1, p0, i1, p1],
          [i1, p1, i0, p1],
          [i0, p1, i0, p0],
        ]),
      );
    }
  }

  let layers: LayerDraw[] = [];
  let bodyShare: number | null = null;
  let layerParts: { node: Object3D; drop(): void }[] = [];
  type LayerPass = { slot: LayerDraw["slot"]; scene: Scene; band: [number, number] | null; shaderId: string | null; over: boolean };
  /** In `planLayerPasses`' order. */
  let layerPasses: LayerPass[] = [];
  /** Compiled shader materials carried across rebuilds by layer/slot/source, so pans and style edits never recompile. */
  let shaderMaterials = new Map<string, BuiltShadeMaterial>();
  let carriedShaderMaterials = new Map<string, BuiltShadeMaterial>();
  /** A shape colour, `0xRRGGBBAA`, as three takes it. */
  const rgbaColour = (rgba: number) => ({ rgb: tint(`#${(rgba >>> 8).toString(16).padStart(6, "0")}`), alpha: (rgba & 255) / 255 });
  const mutedCss = () => (typeof document !== "undefined" ? getComputedStyle(document.documentElement).getPropertyValue("--ink-3").trim() : "") || palette.ink;
  const tokenVec = (word: string) => {
    const { rgb, alpha } = hued(word);
    return new Vector4(rgb.r, rgb.g, rgb.b, alpha);
  };
  const shaderTokens: ShadeUniforms["tokens"] = {
    up: uniform(tokenVec(palette.up)),
    down: uniform(tokenVec(palette.down)),
    ink: uniform(tokenVec(palette.ink)),
    accent: uniform(tokenVec(palette.accent)),
    muted: uniform(tokenVec(mutedCss())),
  };
  const shadeUniforms: ShadeUniforms = { perIndex, pxPerPrice, dprPx, tokens: shaderTokens };
  /** A `foot` layer's: its y is 0..1 of the strip, so its device px per unit stand for the price's. */
  const footPx = uniform(1);
  const footUniforms: ShadeUniforms = { ...shadeUniforms, pxPerPrice: footPx };
  const footCircles = circleMaterial(perIndex, footUniforms);
  /** The whole foot's share of the price area (`setFoot`). */
  let footShare = 0;
  /** The foot's CSS px per unit of its 0..1: its strip's height, or its share of the price area's. */
  const footPerUnit = () => {
    const own = view.strips[bandOf(series)?.strip ?? -1];
    return own ? own.h : view.priceH * footShare;
  };
  const updateShaderTokens = () => {
    const setToken = (u: UniformNode<"vec4">, word: string) => {
      const { rgb, alpha } = hued(word);
      u.value.set(rgb.r, rgb.g, rgb.b, alpha);
    };
    setToken(shaderTokens.up, palette.up);
    setToken(shaderTokens.down, palette.down);
    setToken(shaderTokens.ink, palette.ink);
    setToken(shaderTokens.accent, palette.accent);
    setToken(shaderTokens.muted, mutedCss());
  };

  /** `rectMesh`'s two materials, each instance its own `rectColour`; never a layer's to dispose. */
  const rectMaterial = (transparent: boolean) => {
    const material = flat(new MeshBasicNodeMaterial({ transparent }));
    material.colorNode = attribute<"vec4">("rectColour");
    return material;
  };
  const rectMaterials = { opaque: rectMaterial(false), translucent: rectMaterial(true) };
  /** `circleMesh`'s material in the price's x; a dock's is its own, over its band's width. */
  const plainCircles = circleMaterial(perIndex, shadeUniforms);
  /** Each layer's raster textures and material by layer id, kept across `setLayers` while its arrays are the same. */
  type HeldRaster = { value: Float32Array; w: number; h: number; lut: Uint8Array; texture: DataTexture; ramp: DataTexture; built: RasterMaterial };
  let rasters = new Map<string, HeldRaster>();
  const dropRaster = (held: HeldRaster) => (held.texture.dispose(), held.ramp.dispose(), held.built.material.dispose());
  function holdRaster(held: HeldRaster | undefined, r: LayerRaster): HeldRaster {
    if (!held) {
      const [texture, ramp] = [rasterTexture(r.value, r.w, r.h), rampTexture(r.lut)];
      held = { value: r.value, w: r.w, h: r.h, lut: r.lut, texture, ramp, built: rasterMaterial(texture, ramp, shadeUniforms) };
    }
    if (held.value !== r.value || held.w !== r.w || held.h !== r.h) {
      held.texture.dispose();
      held.texture = held.built.values.value = rasterTexture(r.value, r.w, r.h);
      held.built.size.value.set(r.w, r.h);
      Object.assign(held, { value: r.value, w: r.w, h: r.h });
    }
    if (held.lut !== r.lut) {
      held.ramp.dispose();
      held.ramp = held.built.ramp.value = rampTexture(r.lut);
      held.lut = r.lut;
    }
    held.built.scale.value = SCALES[r.scale];
    held.built.opacity.value = r.opacity;
    return held;
  }

  /**
   * A layer's box texts as last baked (`Baked`): its pass's scene, a dock's width in CSS px (its x is 0..1 of it, not a bar index),
   * whether it is the foot's (its y is 0..1 of the strip, not a price), the px per x and per y the bake was taken at, how many it holds,
   * whether the zoom shows them, and the count of them drawn the pane was last told (`onTexts`), -1 before any.
   */
  type Bake = Baked & { id: string; host: Scene; dock: number | null; foot: boolean; sets: BoxTexts[]; perIndex: number; perPrice: number; count: number; shown: boolean; told: number; meshes: Mesh[] };
  let bakes = new Map<string, Bake>();
  /** A box text picture's margin round its text, CSS px: the halo's widest blur. */
  const HALO_PX = 4;
  const dropBake = (b: Bake) => {
    for (const made of b.meshes) {
      made.removeFromParent();
      const material = made.material as MeshBasicNodeMaterial;
      made.geometry.dispose(), material.map?.dispose(), material.dispose();
    }
    b.meshes = [];
  };
  /** CSS px per x (a bar index, or a dock's 0..1) and per y (a price, or the foot's 0..1) in the view. */
  const pxPer = (b: Bake) => [b.dock ?? plotW / Math.max(view.i1 - view.i0, 1e-9), b.foot ? footPerUnit() : view.priceH / Math.max(view.p1 - view.p0, 1e-9)] as const;
  /** Each bake taken again where `rebakeDue`, else shown or hidden by the zoom. */
  const placeBakes = () => {
    for (const b of bakes.values()) rebakeDue(b, view, [plotW, view.priceH]) ? bake(b) : showBake(b);
  };
  /** Shown while neither scale has shrunk past `BOX_TEXT_SHRINK` of the bake's. */
  const showBake = (b: Bake) => {
    const [perIndex, perPrice] = pxPer(b);
    b.shown = perIndex >= BOX_TEXT_SHRINK * b.perIndex && perPrice >= BOX_TEXT_SHRINK * b.perPrice;
    for (const made of b.meshes) made.visible = b.shown;
    const drawn = b.shown ? b.count : 0;
    if (drawn !== b.told) textsHook?.(b.id, (b.told = drawn));
  };
  /**
   * Bakes `b`'s boxes inside the view widened by its own size each way, every text at the one size and in the form `boxTextFit`
   * chooses, or none, in `--ink` haloed as the legend is. One picture per distinct text and size, one mesh per atlas page.
   */
  function bake(b: Bake): void {
    dropBake(b);
    Object.assign(b, { span: null, count: 0 });
    if (view.priceH <= 0) return;
    const [perIndex, perPrice] = pxPer(b);
    const [w, h] = [view.i1 - view.i0, view.p1 - view.p0];
    const span = { ...(b.dock === null ? { i0: view.i0 - w, i1: view.i1 + w } : { i0: -Infinity, i1: Infinity }), ...(b.foot ? { p0: -Infinity, p1: Infinity } : { p0: view.p0 - h, p1: view.p1 + h }) };
    const pictures = atlas();
    const boxes: { set: BoxTexts; k: number; l: number; r: number; lo: number; hi: number; rowPx: number; roomPx: number }[] = [];
    for (const set of b.sets) {
      for (let k = 0; k < set.x0.length; k++) {
        const [l, r, lo, hi] = [Math.min(set.x0[k]!, set.x1[k]!), Math.max(set.x0[k]!, set.x1[k]!), Math.min(set.y0[k]!, set.y1[k]!), Math.max(set.y0[k]!, set.y1[k]!)];
        if (r < span.i0 || l > span.i1 || hi < span.p0 || lo > span.p1) continue;
        boxes.push({ set, k, l, r, lo, hi, rowPx: (hi - lo) * perPrice, roomPx: (r - l) * perIndex });
      }
    }
    const wide12 = new Map<string, number>();
    const words = (n: number, places: 0 | 1 | 2) => boxes[n]!.set.text(boxes[n]!.k, places);
    const fit = boxTextFit(boxes, (n, places) => {
      const one = words(n, places);
      return wide12.get(one) ?? wide12.set(one, measure(one, 12).w).get(one)!;
    });
    const measured = new Map<string, ReturnType<typeof measure>>();
    let count = 0;
    if (fit) {
      boxes.forEach(({ set, l, r, lo, hi }, n) => {
        const one = words(n, fit.places[n] as 0 | 1 | 2);
        const text = measured.get(one) ?? measured.set(one, measure(one, fit.px)).get(one)!;
        // The picture keeps room for the halo's blur round the text.
        const frame = { w: text.w + 2 * HALO_PX, h: text.h + 2 * HALO_PX };
        const { at, ax, paint } = boxTextAnchor(set.align, l, r, text.w, HALO_PX);
        pictures.add({ ...frame, ax, ay: frame.h / 2 }, [at, (lo + hi) / 2 - origin], (ctx) => haloed(ctx, text, paint), `${fit.px}|${one}`);
        count++;
      });
    }
    b.meshes = pictures.build(b.foot ? footPx : pxPerPrice, b.dock === null ? undefined : uniform(b.dock).mul(dprPx));
    for (const made of b.meshes) (made.frustumCulled = false), b.host.add(made);
    Object.assign(b, { span, plot: [plotW, view.priceH], perIndex, perPrice, count });
    showBake(b);
  }
  /** `text` in `--ink` over the legend's `--halo`, two `--ground` blurs of 4 and 2 CSS px under it. */
  const haloed = (ctx: CanvasRenderingContext2D, text: ReturnType<typeof measure>, align: "left" | "center" | "right") => {
    // A shadow's blur is in canvas px, which the atlas's scale does not reach.
    const scale = ctx.getTransform().a;
    ctx.shadowColor = palette.ground;
    for (const blur of [4, 2]) {
      ctx.shadowBlur = blur * scale;
      paintText(ctx, text, { x: HALO_PX, y: HALO_PX, w: text.w, h: text.h }, palette.ink, align);
    }
  };

  /** Every layer's raster as one instanced draw (`rasterMesh`), its rects as one (`rectMesh`), its segments as one strip a colour and width, its circles as one instanced draw (`circleMesh`), and its box texts baked (`bake`); y is `price − origin`. */
  function rebuildLayers(): void {
    const gone = new Set<Object3D>(layerParts.map((part) => part.node));
    scriptDashes = scriptDashes.filter((one) => !gone.has(one.made));
    for (const old of layerParts) {
      old.node.removeFromParent();
      old.drop();
    }
    layerParts = [];
    for (const b of bakes.values()) dropBake(b);
    bakes = new Map();
    layerPasses = [];
    carriedShaderMaterials = shaderMaterials;
    shaderMaterials = new Map();
    const rasterKey = (one: LayerDraw, k: number) => one.id ?? `#${k}`;
    const held = new Map<string, HeldRaster>();
    layers.forEach((one, k) => one.raster && held.set(rasterKey(one, k), holdRaster(rasters.get(rasterKey(one, k)), one.raster)));
    for (const [key, old] of rasters) if (!held.has(key)) dropRaster(old);
    rasters = held;
    const planned = planLayerPasses(layers, isWebGPU ? "webgpu" : "webgl2");
    for (const spec of planned) {
      const host = new Scene();
      let shaderId = spec.shaderId;
      for (const item of spec.items) {
        const one = layers[item.layer]!;
        const { rects, circles, segments: sets = [] } = one.shapes;
        if (item.raster && one.raster) {
          const made = rasterMesh(one.raster.quads, origin, rasters.get(rasterKey(one, item.layer))!.built.material);
          made.renderOrder = -1;
          host.add(made);
          layerParts.push({ node: made, drop: () => made.geometry.dispose() });
        }
        if (item.rects && rects?.x0.length) {
          const made = rectMesh(rects, origin, rgbaColour, rectMaterials);
          if (shaderId !== null && one.shader) {
            const id = shaderId;
            const key = `${one.id ?? `#${item.layer}`}\0${one.slot === "dock" ? "d" : "p"}\0${one.shader.module.wrapper}\0${one.shader.module.module}`;
            let built = shaderMaterials.get(key) ?? carriedShaderMaterials.get(key) ?? null;
            try {
              if (built) {
                for (const [name, u] of built.styleUniforms) u.value = one.shader.style[name] ?? (name === "s_opacity" ? 1 : 0);
                if (one.slot === "dock" && one.band) built.dockWidth.value = one.band[1];
              } else {
                built = buildShadeMaterial("webgpu", one.shader.module, one.shader.style, one.slot, one.band?.[1] ?? null, one.slot === "foot" ? footUniforms : shadeUniforms);
              }
              if (built) {
                shaderMaterials.set(key, built);
                attachShadeAttributes(made.geometry, rects, one.shader);
                made.material = built.material;
              } else {
                shaderId = null;
              }
            } catch (err) {
              shaderError?.(id, err instanceof Error ? err.message : String(err));
              shaderId = null;
            }
          }
          host.add(made);
          layerParts.push({ node: made, drop: () => (made.geometry.dispose(), made.dispose()) });
        }
        if (item.segments) {
          for (const set of sets) {
            const pairs = new Map<number, number[][]>();
            for (let i = 0; i < set.x0.length; i++) {
              const rgba = set.rgba[i]!;
              (pairs.get(rgba) ?? pairs.set(rgba, []).get(rgba)!).push([set.x0[i]!, set.y0[i]!, set.x1[i]!, set.y1[i]!]);
            }
            for (const [rgba, at] of pairs) {
              const { rgb, alpha } = rgbaColour(rgba);
              // A dock's x is 0..1 of its band, not a bar index: its dashes would not be px.
              const dash = one.slot === "dock" ? undefined : set.dash;
              const material = sharp(flat(new Line2NodeMaterial({ color: rgb, linewidth: set.widthPx, worldUnits: false, dashed: dash !== undefined, ...(alpha < 1 ? { transparent: true, opacity: alpha } : {}) })));
              const made = strip(at, material);
              made.renderOrder = 1;
              host.add(made);
              if (dash) scriptDashes.push({ made, pairs: at, at: "price", dash, chained: true });
              layerParts.push({ node: made, drop: () => (made.geometry.dispose(), material.dispose()) });
            }
          }
        }
        if (spec.glow)
          for (const set of one.glows ?? []) {
            const at = [...set.x0.keys()].map((i) => [set.x0[i]!, set.y0[i]!, set.x1[i]!, set.y1[i]!]);
            GLOW.forEach(([width, alpha], k) => {
              const material = sharp(flat(new Line2NodeMaterial({ color: rgbaColour(set.rgba[0]!).rgb, linewidth: width, worldUnits: false, transparent: true, opacity: alpha, blending: AdditiveBlending })));
              const made = strip(at, material);
              made.renderOrder = k;
              host.add(made);
              layerParts.push({ node: made, drop: () => (made.geometry.dispose(), material.dispose()) });
            });
          }
        if (item.texts && one.texts) {
          const b: Bake = { id: one.id ?? `#${item.layer}`, host, dock: one.slot === "dock" && one.band ? one.band[1] : null, foot: one.slot === "foot", sets: one.texts, span: null, plot: [0, 0], perIndex: 0, perPrice: 0, count: 0, shown: false, told: -1, meshes: [] };
          bakes.set(b.id, b);
          bake(b);
        }
        if (item.circles && circles?.x.length) {
          const docked = one.slot === "dock" && one.band ? circleMaterial(uniform(one.band[1]).mul(dprPx), shadeUniforms) : null;
          const made = circleMesh(circles, origin, rgbaColour, docked ?? (one.slot === "foot" ? footCircles : plainCircles));
          made.renderOrder = 2;
          host.add(made);
          layerParts.push({ node: made, drop: () => (made.geometry.dispose(), docked?.dispose()) });
        }
      }
      layerPasses.push({ slot: spec.slot, scene: host, band: spec.band, shaderId, over: spec.over === true });
    }
    for (const [key, entry] of carriedShaderMaterials) if (!shaderMaterials.has(key)) entry.material.dispose();
    carriedShaderMaterials = new Map();
    volumes.visible = !footDraws(layers);
    sizeDashes();
  }

  /** The last-price line at the newest close, on a whole device-pixel row like the DOM line it replaced. */
  function placeLast(): void {
    const c = candles.at(-1);
    lastLine.visible = c !== undefined && view.priceH > 0 && look.lastLine;
    if (!c || !lastLine.visible) return;
    const span = Math.max(view.i1 - view.i0, 1e-6);
    const perPrice = (view.priceH * dpr) / Math.max(view.p1 - view.p0, 1e-9);
    const width = Math.max(1, Math.round(dpr));
    const row = Math.round((view.p1 - (last ?? c.c)) * perPrice - width / 2) + width / 2;
    const price = view.p1 - row / perPrice;
    lastLine.geometry.setPositions(positions([[view.i0 - span, price, view.i1 + span, price]]));
    lastLine.computeLineDistances();
    const material = lastLine.material;
    const perPixel = span / Math.max(plotW, 1);
    material.dashSize = 3 * perPixel;
    material.gapSize = 3 * perPixel;
    material.color.copy(PRICE_LINE);
  }

  function add(made: LineSegments2): void {
    top.add(made);
    parts.push({
      node: made,
      drop: () => {
        made.geometry.dispose();
        made.material.dispose();
      },
    });
  }

  /** Every mark's width in whole device pixels, and the window they measure in. */
  function sizeMarks(): void {
    // The drawing buffer, not the CSS box.
    const slot = Math.floor(buffer.w * dpr) / Math.max(view.i1 - view.i0, 1e-9);
    viewLeft.value = view.i0;
    perIndex.value = slot;
    const hollow = style === "hollow_candles";
    const marks = markWidths(slot, dpr, look.border || hollow, bodyShare ?? undefined);
    // Under a 3 px slot the wick alone is the bar.
    const [body, thin, rimmed] = [marks.body, slot < 3, marks.inset > 0];
    wickPx.value = marks.wick;
    bodyPx.value = body;
    innerPx.value = marks.inner;
    insetPx.value = marks.inset;
    rowsPx.value = marks.rows;
    gapPx.value = marks.gap;
    wickTiles.value = marks.tiled ? 1 : 0;
    tickPx.value = marks.tick;
    pxPerPrice.value = (view.priceH * dpr) / Math.max(view.p1 - view.p0, 1e-9);
    markerPx.value = Math.round(MARKER * dpr);
    glyphPx.value = Math.round(GLYPH * dpr);
    dprPx.value = dpr;
    for (const [width, one] of thinBars) one.px.value = thinPx(width);
    for (const one of markSizes.values()) {
      one.size.value = markPx(one.style, one.width, dpr);
      one.arm.value = Math.max(1, Math.round(one.width * dpr));
    }
    const candled = CANDLED.has(style);
    rims.visible = candled && !thin && rimmed;
    bodies.visible = (candled && !thin && (look.body || rimmed)) || (style === "high_low" && !thin);
    wicks.visible = (candled && look.wick) || style === "bars" || (style === "volume_candles" && look.wick) || (style === "high_low" && thin);
    ticks.visible = style === "bars" && marks.tick > 0;
    columns.visible = style === "columns";
    fats.visible = style === "volume_candles";
    dots.visible = style === "line_markers" && slot >= 3 * markerPx.value;
    for (const material of kagi) material.linewidth = kagiWidth(slot / dpr);
  }

  /** The series that tints the candles: the last visible barcolor. */
  const tintingOf = (all: Series[]) => all.findLast((one) => one.style === "barcolor" && !one.hidden);

  /** The band's columns and colours off `series`: none while its histogram is hidden, its scale either way. */
  function placeBand(): void {
    const bars = bandOf(series);
    band = bars && !bars.hidden ? bars.values : null;
    bandColours = bars?.colors ?? [];
    // One material draws every column: the first served colour's alpha is theirs.
    const first = bandColours.find((c) => c);
    volumeMaterial.opacity = first ? parseColour(first, palette).alpha : palette.volumeAlpha;
    tailV = 0;
    const tinting = tintingOf(series);
    barTints = tinting ? tinting.values.map((v, i) => (v == null ? null : tinting.colors ? (tinting.colors[i] ?? null) : tinting.color)) : [];
  }

  /** Every candle's instances, and each mesh's count. */
  function writeCandles(): void {
    grow(candles.length);
    most = Math.max(1e-9, ...candles.map((c) => c.v));
    candles.forEach((c, at) => write(c, at));
    // A recolour draws again: three 0.186.1 synced instanceColor once per nodeFrame.frameId, which advances only in its
    // animation loop. 0.187 binds the attribute by version (`Instance.js`), so this may be dead; dropping it needs a pixel check.
    twice = true;
    for (const target of bars()) {
      target.count = target === ticks ? candles.length * 2 : target === volumes && !band ? 0 : candles.length;
      sendWhole(target.instanceMatrix);
      if (target.instanceColor) sendWhole(target.instanceColor);
    }
  }

  function frameCameras(): void {
    camera.left = view.i0;
    camera.right = view.i1;
    camera.bottom = view.p0 - origin;
    camera.top = view.p1 - origin;
    camera.updateProjectionMatrix();
    dockCamera.bottom = camera.bottom;
    dockCamera.top = camera.top;
    dockCamera.updateProjectionMatrix();
    floor.value = camera.bottom;
    viewTop.value = camera.top;
    volumeCamera.left = view.i0;
    volumeCamera.right = view.i1;
    const own = view.strips[bandOf(series)?.strip ?? -1];
    volumeCamera.bottom = own ? own.p0 : 0;
    const tail = candles.length - 1 <= view.i1 ? tailV : 0;
    volumeCamera.top = own ? own.p1 : Math.max(bandTop(series, view.i0, view.i1), tail, 1e-6) / volumeBand(overPrice(layers));
    volumeCamera.updateProjectionMatrix();
    footCamera.left = view.i0;
    footCamera.right = view.i1;
    footCamera.bottom = -origin;
    footCamera.top = (own || footShare <= 0 ? 1 : 1 / footShare) - origin;
    footCamera.updateProjectionMatrix();
    footPx.value = footPerUnit() * dpr;
    strips(view.strips.length);
    view.strips.forEach((strip, k) => {
      const at = stripCameras[k];
      if (!at) return;
      at.left = view.i0;
      at.right = view.i1;
      at.bottom = strip.p0 - origin;
      at.top = strip.p1 - origin;
      at.updateProjectionMatrix();
      stripPx[k]!.value = (strip.h * dpr) / Math.max(strip.p1 - strip.p0, 1e-9);
      stripEnds[k]![0].value = at.bottom;
      stripEnds[k]![1].value = at.top;
    });
  }

  /** Reads a frame's `n` passes' timestamps and answers each of `timed`'s ms; frames drawn while it reads are not timed. */
  const readStamps = (n: number, timed: { id: string; k: number }[]) => {
    const { set, resolve, read } = stamps!;
    const encoder = device!.createCommandEncoder();
    encoder.resolveQuerySet(set, 0, 4 * n, resolve, 0);
    encoder.copyBufferToBuffer(resolve, 0, read, 0, 32 * n);
    device!.queue.submit([encoder.finish()]);
    reading = true;
    void read
      .mapAsync(GPUMapMode.READ, 0, 32 * n)
      .then(() => {
        const times = new BigUint64Array(read.getMappedRange(0, 32 * n));
        if (!disposed) for (const { id, k } of timed) shaderTime?.(id, passMs(times, k));
        read.unmap();
      })
      // `dispose` destroys the buffer under a pending map.
      .catch(() => {})
      .finally(() => {
        reading = false;
      });
  };

  function paint(): void {
    // The first pass clears the whole canvas, unscissored: the volume band, in
    // the price's region or its own strip; the marks land on top of it, and
    // each strip in its own band (viewports are CSS px from the top). A pane 0
    // tall (another maximized) draws nothing.
    // The layers' passes are the price's region, so each is scissored to the plot; a dock to its band in it.
    const price = { top: view.priceTop, h: view.priceH };
    type Pass = [Scene, OrthographicCamera, { top: number; h: number; left?: number; w?: number; clip?: number }, string | null];
    // A dock is a column of its own: every other pass in the price area is scissored where the docks begin, its viewport (the x scale) unchanged.
    const clipped = (at: { top: number; h: number }) => ({ ...at, clip: passClip(buffer.w, layers) });
    const toPass = (p: LayerPass): Pass =>
      p.band
        ? [p.scene, dockCamera, { ...price, left: buffer.w - p.band[0] - p.band[1], w: p.band[1] }, p.shaderId]
        : p.slot === "foot"
          ? [p.scene, footCamera, view.strips[bandOf(series)?.strip ?? -1] ?? clipped(price), p.shaderId]
          : [p.scene, camera, clipped(price), p.shaderId];
    const under = layerPasses.filter((p) => !p.over);
    const own = under.findIndex((p) => p.slot === "dock" || p.slot === "above");
    const [before, after] = own < 0 ? [under, []] : [under.slice(0, own), under.slice(own)];
    const passes: Pass[] = [
      [backScene, camera, price, null],
      [volumeScene, volumeCamera, view.strips[bandOf(series)?.strip ?? -1] ?? price, null],
      ...before.map(toPass),
      [scene, camera, price, null],
      ...after.map(toPass),
      [top, camera, price, null],
      ...layerPasses.filter((p) => p.over).map(toPass),
      ...view.strips.map((strip, k): Pass => [stripScenes[k]!, stripCameras[k]!, strip, null]),
    ];
    let first = true;
    // A frame with a shader pass times every pass: a pass's ms needs the end of the one before it.
    const timing = stamps !== null && !reading && passes.length <= TIMED_PASSES && passes.some((p) => p[3] !== null);
    let n = 0;
    const timed: { id: string; k: number }[] = [];
    for (const [what, through, at, shaderId] of passes) {
      if (at.h <= 0) continue;
      const [left, w] = [at.left ?? 0, at.w ?? buffer.w];
      renderer.setViewport(left, at.top, w, at.h);
      renderer.setScissor(left, at.top, at.clip ?? w, at.h);
      renderer.setScissorTest(!first);
      renderer.autoClear = first;
      const k = n;
      if (timing) pair = 2 * n++;
      if (shaderId !== null) {
        const ok = runShaderPass(shaderId, { device: rawBackend.device, isDisposed: () => disposed, onError: shaderError }, () => renderer.render(what, through));
        if (ok && timing) timed.push({ id: shaderId, k });
      } else {
        renderer.render(what, through);
      }
      pair = null;
      first = false;
    }
    if (first) renderer.clear();
    renderer.setScissorTest(false);
    renderer.setViewport(0, 0, buffer.w, buffer.h);
    renderer.autoClear = true;
    if (timed.length > 0) readStamps(n, timed);
    park(renderer);
    if (twice) {
      twice = false;
      touch();
    }
  }

  const backend = () => ((renderer.backend as { isWebGPUBackend?: boolean }).isWebGPUBackend ? "webgpu" : "webgl2") as "webgpu" | "webgl2";

  return {
    output: () => output,
    setMarks(m) {
      marked = true;
      candles = m.candles;
      objects = m.objects;
      series = m.series;
      style = m.style;
      last = m.last;
      strokes = m.strokes;
      // y is `price − origin`, so Float32 never holds a raw price.
      origin = candles[0]?.c ?? 0;
      placeBand();
      writeCandles();
      sizeMarks();
      rebuildClose();
      rebuildStyle();
      rebuildSeries();
      // Positions are `price − origin`, which this rebuild may have moved.
      rebuildCompare();
      rebuildObjects();
      rebuildLayers();
      placeLast();
      frameCameras();
      touch();
    },
    setSeries(next) {
      const [was, columns] = [bandOf(series), band];
      // A tick: the values it moved, where they are drawn.
      const tails = seriesTail(series, next);
      if (tails && retail(next, tails)) {
        frameCameras();
        return touch();
      }
      const tints = barTints;
      series = next;
      placeBand();
      const now = bandOf(series);
      const same = columns?.length === band?.length && (band ?? []).every((v, i) => v === columns![i]) && (now?.colors ?? []).every((c, i) => c === was?.colors?.[i]);
      const tinted = tints.length === barTints.length && tints.every((c, i) => c === barTints[i]);
      if (!same || !tinted) writeCandles();
      rebuildSeries();
      frameCameras();
      touch();
    },
    setLast(c, append, close) {
      const at = append ? candles.length : candles.length - 1;
      if (at < 0) return;
      const was = append ? undefined : candles[at]!;
      if (append) {
        grow(at + 1);
        if (bodies.count !== at) {
          // The mesh was regrown: its instances are empty, so rewrite them all.
          candles.forEach((one, k) => write(one, k));
        }
        candles = [...candles, c];
        for (const target of [rims, bodies, wicks, columns, fats, dots]) target.count = candles.length;
        volumes.count = band ? candles.length : 0;
        ticks.count = candles.length * 2;
      } else {
        candles = [...candles.slice(0, at), c];
      }
      last = close;
      // A colour written draws again as `writeCandles` does (its note on `frameId`): a new bar's, or one that turned.
      if (!was || rising(was, at) !== rising(c, at)) twice = true;
      // The band is Volume's: a live tail's column is the stream's own volume until a reread brings the binding's.
      write(c, at, c.v);
      updated(at, 1);
      if (CLOSED.has(style)) tickClose(at);
      placeLast();
      if (band && c.v > bandTop(series, view.i0, view.i1)) {
        tailV = c.v;
        frameCameras();
      }
      touch();
    },
    setAt(c) {
      const at = c.i;
      if (at < 0 || at >= candles.length - 1) return;
      candles = [...candles.slice(0, at), c, ...candles.slice(at + 1)];
      // A closed bar's column is its row's own (the binding's) where the band holds it; the stream's only where it does not yet.
      write(c, at, closedVolume(band, c));
      twice = true;
      const next = candles[at + 1]!;
      // The tail's column is the stream's own volume, as `setLast` wrote it.
      write(next, at + 1, at + 1 === candles.length - 1 ? next.v : undefined);
      updated(at, 2);
      if (CLOSED.has(style)) tickClose(at);
      touch();
    },
    setSeriesHidden(hidden) {
      if (main.visible === !hidden) return;
      main.visible = over.visible = !hidden;
      touch();
    },
    setBodyShare(share) {
      if (bodyShare === share) return;
      bodyShare = share;
      sizeMarks();
      touch();
    },
    setFoot(share) {
      if (footShare === share) return;
      footShare = share;
      frameCameras();
      // The foot's box texts were sized at the old share's px per unit.
      for (const b of bakes.values()) if (b.foot) bake(b);
      touch();
    },
    setLook(next) {
      look = next;
      UP = tint(next.bodyUp);
      DOWN = tint(next.bodyDown);
      WICK_UP = tint(next.wickUp);
      WICK_DOWN = tint(next.wickDown);
      RIM_UP = tint(next.borderUp);
      RIM_DOWN = tint(next.borderDown);
      HOLLOW = tint(next.ground);
      BAR_UP = tint(next.barUp);
      BAR_DOWN = tint(next.barDown);
      COL_UP = tint(next.columnUp);
      COL_DOWN = tint(next.columnDown);
      BRICK_UP = tint(next.brickUp);
      BRICK_DOWN = tint(next.brickDown);
      HILO = tint(next.highLow);
      LINE = tint(next.line);
      writeCandles();
      sizeMarks();
      rebuildClose();
      rebuildStyle();
      placeLast();
      touch();
    },
    setPalette(next) {
      palette = next;
      GROUND = tint(next.ground);
      PRICE_LINE = tint(next.priceLine);
      tintTones.clear();
      bandTones.clear();
      closeLine.material.linewidth = next.stroke;
      areaAlpha.value = next.volumeAlpha;
      placeBand();
      writeCandles();
      sizeMarks();
      rebuildClose();
      rebuildStyle();
      rebuildSeries();
      rebuildCompare();
      rebuildObjects();
      updateShaderTokens();
      rebuildLayers();
      placeLast();
      touch();
    },
    setObjects(next) {
      objects = next;
      rebuildObjects();
      touch();
    },
    setHLine(id, price) {
      objects = objects.map((o) => (o.kind === "horizontal" && o.id === id ? { ...o, price } : o));
      rebuildObjects();
      touch();
    },
    setLayers(next, hooks) {
      if (hooks) {
        shaderTime = hooks.onShaderTime ?? opts.onShaderTime;
        shaderError = hooks.onShaderError ?? opts.onShaderError;
        textsHook = hooks.onTexts ?? opts.onTexts;
      }
      layers = next;
      rebuildLayers();
      // A raster arriving or leaving resizes the volume band.
      frameCameras();
      touch();
    },
    writeRaster(id, first, last) {
      const held = rasters.get(id);
      if (!held) return;
      // P3's partial upload: the columns uploaded as their own texture, then copied in on the GPU (both backends).
      const columns = rasterTexture(rasterColumns(held.value, held.w, held.h, first, last), last - first + 1, held.h);
      renderer.copyTextureToTexture(columns, held.texture, null, new Vector2(first, 0));
      columns.dispose();
      touch();
    },
    setRasterCut(id, lo, hi, top) {
      const held = rasters.get(id);
      if (!held) return;
      held.built.lo.value = lo;
      held.built.hi.value = hi;
      held.built.top.value = top;
      touch();
    },
    setCompare(lines) {
      compares = lines;
      rebuildCompare();
      touch();
    },
    setView(v) {
      view = v;
      sizeMarks();
      placeBaseline();
      sizeDashes();
      frameCameras();
      if (
        (fitKey() !== fitted && series.some((one) => one.boxes?.some((box) => box.text !== "" && box.text_size === "auto"))) ||
        (seenKey() !== seen && series.some((one) => one.boxes?.some(trackedBox))) ||
        outOfReach()
      )
        rebuildSeries();
      if (!objectsStand(built, view)) rebuildObjects();
      placeBakes();
      placeLast();
      touch();
    },
    resize(w, h, ratio, device) {
      plotW = Math.max(w, 1);
      dpr = Math.max(ratio, 1);
      buffer = { w: (Math.max(backing(w, dpr, device?.[0]), 1) + 0.5) / dpr, h: (Math.max(backing(h, dpr, device?.[1]), 1) + 0.5) / dpr };
      renderer.setPixelRatio(dpr);
      renderer.setSize(buffer.w, buffer.h, false);
      sizeMarks();
      // The strips' px per value are `frameCameras`', which a view that moved nothing never reruns.
      frameCameras();
      // Circles and fixed-size marks are drawn in pixels: a new width reshapes them, and refits box texts.
      rebuildObjects();
      placeBakes();
      sizeDashes();
      placeLast();
      // A new size empties the drawing buffer: drawn again in this task, or the page is composited with a blank plot.
      if (!marked) return touch();
      frames.now();
    },
    draw: frames.draw,
    setHidden: frames.hide,
    backend,
    dispose() {
      disposed = true;
      unheed();
      frames.dispose();
      for (const entry of shaderMaterials.values()) entry.material.dispose();
      shaderMaterials.clear();
      for (const held of rasters.values()) dropRaster(held);
      rasters.clear();
      for (const b of bakes.values()) dropBake(b);
      if (stamps) for (const one of Object.values(stamps)) one.destroy();
      void disposeRenderer(renderer, canvas);
    },
  };
}
