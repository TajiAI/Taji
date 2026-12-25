import { expect, test } from "bun:test";
import { Color, InstancedBufferAttribute, Line2NodeMaterial, InstancedInterleavedBuffer, InstancedMesh, InterleavedBufferAttribute, Matrix4, MeshBasicNodeMaterial, PlaneGeometry, Quaternion, Vector3, Vector4, WebGPUBackend } from "three/webgpu";
import { uniform } from "three/tsl";
// @ts-expect-error -- @types/three types no renderer internals
import WebGLAttributeUtils from "three/src/renderers/webgl-fallback/utils/WebGLAttributeUtils.js";
import { attachShadeAttributes, buildShadeMaterial, emptyLine, circleInstances, sphereShade, planLayerPasses, rasterColumns, rasterEntry, rasterInstances, passMs, rectMesh, sendPart, sendWhole, stamper, runShaderPass } from "./render";
import type { LayerDraw, LayerShader } from "./draw";
import { NOT_RECORDED, OUT_OF_BOOK, type ShaderModule } from "@taji/plugin/layer";
import { entry } from "@taji/plugin/layer/stock";
import type { RasterQuads } from "./layers";

test("a layer's 200,000 rects are one instanced draw, each its span either way round and its straight-alpha colour", () => {
  const n = 200_000;
  const [x0, x1, y0, y1] = [new Float64Array(n), new Float64Array(n), new Float64Array(n), new Float64Array(n)];
  const rgba = new Uint32Array(n);
  for (let i = 0; i < n; i++) {
    [x0[i], x1[i]] = i % 2 ? [i + 0.5, i] : [i, i + 0.5];
    [y0[i], y1[i]] = [100 + i, 102 + i];
    rgba[i] = i % 2 ? 0xff000080 : 0x00ff00ff;
  }
  const colour = (c: number) => ({ rgb: new Color(c >>> 8), alpha: (c & 255) / 255 });
  const materials = { opaque: new MeshBasicNodeMaterial(), translucent: new MeshBasicNodeMaterial({ transparent: true }) };
  const rects = { x0, x1, y0, y1, rgba, row: new Uint32Array(n) };
  const made = rectMesh(rects, 100, colour, materials);
  expect(made).toBeInstanceOf(InstancedMesh);
  expect(made.count).toBe(n);
  expect(made.material).toBe(materials.translucent);
  const colours = made.geometry.getAttribute("rectColour") as InstancedBufferAttribute;
  expect(colours.isInstancedBufferAttribute).toBe(true);
  expect(colours.count).toBe(n);
  const [at, scale] = [new Vector3(), new Vector3()];
  for (const i of [0, 7, n - 1]) {
    made.getMatrixAt(i, new Matrix4()).decompose(at, new Quaternion(), scale);
    expect([at.x, at.y, scale.x, scale.y]).toEqual([i + 0.25, i + 1, 0.5, 2]);
    const red = i % 2 === 1;
    expect([colours.getX(i), colours.getY(i), colours.getZ(i), colours.getW(i)]).toEqual([red ? 1 : 0, red ? 0 : 1, 0, red ? 128 / 255 : 1].map(Math.fround));
  }
  expect(rectMesh({ ...rects, rgba: new Uint32Array(n).fill(0x00ff00ff) }, 100, colour, materials).material).toBe(materials.opaque);
});

const PROFILE_FIELDS = ["price", "value", "calls", "puts", "d0", "d1_7", "d8_30", "d31_60", "d61_120", "d121"];
const PROFILE_MODULE: ShaderModule = {
  wrapper: `fn layer_shade(${PROFILE_FIELDS.map((f) => `r_${f}: f32, `).join("")}s_opacity: f32, s_buckets: f32, quv: vec2f, size_px: vec2f, t: f32, base: vec4f, up: vec4f, down: vec4f, ink: vec4f, accent: vec4f, muted: vec4f) -> vec4f { return shade(ShadeIn(Row(${PROFILE_FIELDS.map((f) => `r_${f}`).join(", ")}), Style(s_opacity, s_buckets), Tokens(up, down, ink, accent, muted), quv, size_px, t, base)); }\n`,
  module: `struct Row { ${PROFILE_FIELDS.map((f) => `${f}: f32`).join(", ")} }\nstruct Style { opacity: f32, buckets: f32 }\nstruct Tokens { up: vec4f, down: vec4f, ink: vec4f, accent: vec4f, muted: vec4f }\nstruct ShadeIn { row: Row, style: Style, tokens: Tokens, uv: vec2f, size_px: vec2f, t: f32, base: vec4f }\nfn shade(in: ShadeIn) -> vec4f { return in.base; }\n`,
  row: PROFILE_FIELDS,
  style: ["opacity", "buckets"],
};

const sampleShader = (n: number): LayerShader => ({
  module: PROFILE_MODULE,
  attributes: Object.fromEntries(PROFILE_FIELDS.map((f, k) => [`r_${f}`, Float32Array.from({ length: n }, (_, i) => (k + 1) * 10 + i)])),
  t: Float32Array.from({ length: n }, (_, i) => (i + 1) / (n + 1)),
  style: { s_opacity: 0.75, s_buckets: 1 },
});

test("a shaded layer packs rect spans, t and every r_<field> into one instanced interleaved buffer of vec4s", () => {
  const rects = {
    x0: new Float64Array([0, 0.8, 0.2]),
    x1: new Float64Array([0.5, 0.2, 0.2]),
    y0: new Float64Array([100, 105, 110]),
    y1: new Float64Array([102, 101, 113]),
    rgba: new Uint32Array([0x00ff00ff, 0xff000080, 0x0000ffff]),
    row: new Uint32Array([0, 1, 2]),
  };
  const shader = sampleShader(3);
  const colour = (c: number) => ({ rgb: new Color(c >>> 8), alpha: (c & 255) / 255 });
  const materials = { opaque: new MeshBasicNodeMaterial(), translucent: new MeshBasicNodeMaterial({ transparent: true }) };
  const made = rectMesh(rects, 100, colour, materials);
  attachShadeAttributes(made.geometry, rects, shader);

  const span = made.geometry.getAttribute("rectSpan") as InterleavedBufferAttribute;
  const s0 = made.geometry.getAttribute("shade_0") as InterleavedBufferAttribute;
  const s1 = made.geometry.getAttribute("shade_1") as InterleavedBufferAttribute;
  const s2 = made.geometry.getAttribute("shade_2") as InterleavedBufferAttribute;
  // All instanced shade attributes share one InstancedInterleavedBuffer so 10+ row columns never exceed WebGPU's 8-buffer limit.
  expect(span.data).toBeInstanceOf(InstancedInterleavedBuffer);
  expect(s0.data).toBe(span.data);
  expect(s1.data).toBe(span.data);
  expect(s2.data).toBe(span.data);
  expect([span.itemSize, span.offset, s0.itemSize, s0.offset, s1.offset, s2.offset]).toEqual([2, 0, 4, 2, 6, 10]);

  // Spans are positive either way round (negative bars draw x0 > x1).
  expect([span.getX(0), span.getY(0)]).toEqual([0.5, 2].map(Math.fround));
  expect([span.getX(1), span.getY(1)]).toEqual([0.6, 4].map(Math.fround));
  expect([span.getX(2), span.getY(2)]).toEqual([0, 3].map(Math.fround));

  // Instance 1: t then the 10 r_* fields in module.row order, trailing lane 0.
  expect([s0.getX(1), s0.getY(1), s0.getZ(1), s0.getW(1)]).toEqual([2 / 4, 11, 21, 31].map(Math.fround));
  expect([s1.getX(1), s1.getY(1), s1.getZ(1), s1.getW(1)]).toEqual([41, 51, 61, 71].map(Math.fround));
  expect([s2.getX(1), s2.getY(1), s2.getZ(1), s2.getW(1)]).toEqual([81, 91, 101, 0].map(Math.fround));
});

test("only WebGPU gives a shaded layer with rects its own pass at its slot's place; WebGL2 and unshaded or rect-less layers stay plain", () => {
  const oneRect = { x0: new Float64Array([0]), x1: new Float64Array([1]), y0: new Float64Array([1]), y1: new Float64Array([2]), rgba: new Uint32Array([0xffffffff]), row: new Uint32Array([0]) };
  const oneSeg = [{ x0: new Float64Array([0]), y0: new Float64Array([1]), x1: new Float64Array([1]), y1: new Float64Array([1]), rgba: new Uint32Array([0xffffffff]), row: new Uint32Array([0]), widthPx: 1 as const }];
  const shader = sampleShader(1);
  const layers: LayerDraw[] = [
    { id: "b0", slot: "behind", band: null, shapes: { rects: oneRect }, shader: null },
    { id: "b1", slot: "behind", band: null, shapes: { rects: oneRect, segments: oneSeg }, shader },
    { id: "b2", slot: "behind", band: null, shapes: { segments: oneSeg }, shader: null },
    { id: "d0", slot: "dock", band: [0, 125], shapes: { rects: oneRect }, shader },
    { id: "d1", slot: "dock", band: [131, 125], shapes: { segments: oneSeg }, shader }, // shader set but no rects
    { id: "a0", slot: "above", band: null, shapes: { rects: oneRect }, shader: null },
  ];

  const gpu = planLayerPasses(layers, "webgpu");
  expect(gpu).toEqual([
    { slot: "behind", band: null, shaderId: null, items: [{ layer: 0, raster: false, rects: true, segments: false, circles: false, texts: false }] },
    { slot: "behind", band: null, shaderId: "b1", items: [{ layer: 1, raster: false, rects: true, segments: false, circles: false, texts: false }] },
    {
      slot: "behind",
      band: null,
      shaderId: null,
      items: [
        { layer: 1, raster: false, rects: false, segments: true, circles: false, texts: false },
        { layer: 2, raster: false, rects: false, segments: true, circles: false, texts: false },
      ],
    },
    { slot: "dock", band: [0, 125], shaderId: "d0", items: [{ layer: 3, raster: false, rects: true, segments: false, circles: false, texts: false }] },
    { slot: "dock", band: [131, 125], shaderId: null, items: [{ layer: 4, raster: false, rects: false, segments: true, circles: false, texts: false }] },
    { slot: "above", band: null, shaderId: null, items: [{ layer: 5, raster: false, rects: true, segments: false, circles: false, texts: false }] },
  ]);

  const gl = planLayerPasses(layers, "webgl2");
  expect(gl.every((p) => p.shaderId === null)).toBe(true);
  expect(gl).toEqual([
    {
      slot: "behind",
      band: null,
      shaderId: null,
      items: [
        { layer: 0, raster: false, rects: true, segments: false, circles: false, texts: false },
        { layer: 1, raster: false, rects: true, segments: true, circles: false, texts: false },
        { layer: 2, raster: false, rects: false, segments: true, circles: false, texts: false },
      ],
    },
    { slot: "dock", band: [0, 125], shaderId: null, items: [{ layer: 3, raster: false, rects: true, segments: false, circles: false, texts: false }] },
    { slot: "dock", band: [131, 125], shaderId: null, items: [{ layer: 4, raster: false, rects: false, segments: true, circles: false, texts: false }] },
    { slot: "above", band: null, shaderId: null, items: [{ layer: 5, raster: false, rects: true, segments: false, circles: false, texts: false }] },
  ]);
});

test("a layer's circles are planned: alone in a plain pass, after a shaded layer's rects in the following plain pass; a layer with no shapes is not", () => {
  const oneRect = { x0: new Float64Array([0]), x1: new Float64Array([1]), y0: new Float64Array([1]), y1: new Float64Array([2]), rgba: new Uint32Array([0xffffffff]), row: new Uint32Array([0]) };
  const oneCircle = { x: new Float64Array([0]), y: new Float64Array([1]), rPx: new Float32Array([4]), rgba: new Uint32Array([0xffffffff]), row: new Uint32Array([0]) };
  const layers: LayerDraw[] = [
    { id: "c", slot: "behind", band: null, shapes: { circles: oneCircle }, shader: null },
    { id: "s", slot: "above", band: null, shapes: { rects: oneRect, circles: oneCircle }, shader: sampleShader(1) },
    { id: "d", slot: "dock", band: [0, 125], shapes: { circles: oneCircle }, shader: null },
    { id: "n", slot: "above", band: null, shapes: { circles: { ...oneCircle, x: new Float64Array(0) } }, shader: null },
  ];
  expect(planLayerPasses(layers, "webgpu")).toEqual([
    { slot: "behind", band: null, shaderId: null, items: [{ layer: 0, raster: false, rects: false, segments: false, circles: true, texts: false }] },
    { slot: "dock", band: [0, 125], shaderId: null, items: [{ layer: 2, raster: false, rects: false, segments: false, circles: true, texts: false }] },
    { slot: "above", band: null, shaderId: "s", items: [{ layer: 1, raster: false, rects: true, segments: false, circles: false, texts: false }] },
    { slot: "above", band: null, shaderId: null, items: [{ layer: 1, raster: false, rects: false, segments: false, circles: true, texts: false }] },
  ]);
  expect(planLayerPasses(layers, "webgl2").at(-1)).toEqual({ slot: "above", band: null, shaderId: null, items: [{ layer: 1, raster: false, rects: true, segments: false, circles: true, texts: false }] });
});

test("a foot layer's pass follows the behind passes, before main, its box texts in its rects' pass or after its shaded rects", () => {
  const oneRect = { x0: new Float64Array([0]), x1: new Float64Array([1]), y0: new Float64Array([0]), y1: new Float64Array([0.5]), rgba: new Uint32Array([0xffffffff]), row: new Uint32Array([0]) };
  const texts = [{ x0: new Float64Array([0]), x1: new Float64Array([1]), y0: new Float64Array([0]), y1: new Float64Array([1]), text: () => "1" }];
  const layers: LayerDraw[] = [
    { id: "b", slot: "behind", band: null, shapes: { rects: oneRect }, shader: null },
    { id: "f", slot: "foot", band: null, shapes: { rects: oneRect }, shader: null, texts },
  ];
  expect(planLayerPasses(layers, "webgl2")).toEqual([
    { slot: "behind", band: null, shaderId: null, items: [{ layer: 0, raster: false, rects: true, segments: false, circles: false, texts: false }] },
    { slot: "foot", band: null, shaderId: null, items: [{ layer: 1, raster: false, rects: true, segments: false, circles: false, texts: true }] },
  ]);
  const shaded: LayerDraw[] = [{ id: "fs", slot: "foot", band: null, shapes: { rects: oneRect }, shader: sampleShader(1), texts }];
  expect(planLayerPasses(shaded, "webgpu")).toEqual([
    { slot: "foot", band: null, shaderId: "fs", items: [{ layer: 0, raster: false, rects: true, segments: false, circles: false, texts: false }] },
    { slot: "foot", band: null, shaderId: null, items: [{ layer: 0, raster: false, rects: false, segments: false, circles: false, texts: true }] },
  ]);
});

test("a layer's glow draws in its own pass at the head of its slot, after the behind heatmap and before every line of the slot", () => {
  const line = { x0: new Float64Array([0]), x1: new Float64Array([1]), y0: new Float64Array([5]), y1: new Float64Array([5]), rgba: new Uint32Array([0x1fc7a0ff]), row: new Uint32Array([0]), widthPx: 1 as const };
  const oneRect = { x0: new Float64Array([0]), x1: new Float64Array([1]), y0: new Float64Array([0]), y1: new Float64Array([9]), rgba: new Uint32Array([0xffffffff]), row: new Uint32Array([0]) };
  const layers: LayerDraw[] = [
    { id: "heat", slot: "behind", band: null, shapes: { rects: oneRect }, shader: null },
    { id: "walls", slot: "above", band: null, shapes: { segments: [line] }, shader: null },
    { id: "odte", slot: "above", band: null, shapes: { segments: [line] }, shader: null, glows: [line] },
  ];
  const none = { raster: false, rects: false, segments: false, circles: false, texts: false };
  expect(planLayerPasses(layers, "webgl2")).toEqual([
    { slot: "behind", band: null, shaderId: null, items: [{ layer: 0, ...none, rects: true }] },
    { slot: "above", band: null, shaderId: null, glow: true, items: [{ layer: 2, ...none }] },
    { slot: "above", band: null, shaderId: null, items: [{ layer: 1, ...none, segments: true }, { layer: 2, ...none, segments: true }] },
  ]);
});

test("a layer's box texts draw in its rects' plain pass, after a shaded layer's rects; a dock's in an over pass after every above pass", () => {
  const oneRect = { x0: new Float64Array([0]), x1: new Float64Array([1]), y0: new Float64Array([1]), y1: new Float64Array([2]), rgba: new Uint32Array([0xffffffff]), row: new Uint32Array([0]) };
  const texts = [{ x0: new Float64Array([0]), x1: new Float64Array([1]), y0: new Float64Array([1]), y1: new Float64Array([2]), text: () => "12" }];
  const layers: LayerDraw[] = [
    { id: "m", slot: "main", band: null, shapes: { rects: oneRect }, shader: null, texts },
    { id: "s", slot: "main", band: null, shapes: { rects: oneRect }, shader: sampleShader(1), texts },
    { id: "d", slot: "dock", band: [0, 125], shapes: { rects: oneRect }, shader: null, texts },
    { id: "ds", slot: "dock", band: [131, 125], shapes: { rects: oneRect }, shader: sampleShader(1), texts },
    { id: "a", slot: "above", band: null, shapes: { rects: oneRect }, shader: null },
  ];
  const none = { raster: false, rects: false, segments: false, circles: false, texts: false };
  expect(planLayerPasses(layers, "webgpu")).toEqual([
    { slot: "main", band: null, shaderId: null, items: [{ ...none, layer: 0, rects: true, texts: true }] },
    { slot: "main", band: null, shaderId: "s", items: [{ ...none, layer: 1, rects: true }] },
    { slot: "main", band: null, shaderId: null, items: [{ ...none, layer: 1, texts: true }] },
    { slot: "dock", band: [0, 125], shaderId: null, items: [{ ...none, layer: 2, rects: true }] },
    { slot: "dock", band: [131, 125], shaderId: "ds", items: [{ ...none, layer: 3, rects: true }] },
    { slot: "above", band: null, shaderId: null, items: [{ ...none, layer: 4, rects: true }] },
    { slot: "dock", band: [0, 125], shaderId: null, over: true, items: [{ ...none, layer: 2, texts: true }] },
    { slot: "dock", band: [131, 125], shaderId: null, over: true, items: [{ ...none, layer: 3, texts: true }] },
  ]);
  expect(planLayerPasses([{ id: "t", slot: "dock", band: [0, 125], shapes: {}, shader: null, texts }], "webgl2")).toEqual([
    { slot: "dock", band: [0, 125], shaderId: null, over: true, items: [{ ...none, layer: 0, texts: true }] },
  ]);
});

test("a main layer's pass follows every behind pass and precedes the docks and above, whatever the layer order", () => {
  const oneRect = { x0: new Float64Array([0]), x1: new Float64Array([1]), y0: new Float64Array([1]), y1: new Float64Array([2]), rgba: new Uint32Array([0xffffffff]), row: new Uint32Array([0]) };
  const layers: LayerDraw[] = [
    { id: "a", slot: "above", band: null, shapes: { rects: oneRect }, shader: null },
    { id: "m", slot: "main", band: null, shapes: { rects: oneRect }, shader: null },
    { id: "d", slot: "dock", band: [0, 125], shapes: { rects: oneRect }, shader: null },
    { id: "b", slot: "behind", band: null, shapes: { rects: oneRect }, shader: null },
    { id: "m2", slot: "main", band: null, shapes: { rects: oneRect }, shader: sampleShader(1) },
  ];
  for (const backend of ["webgpu", "webgl2"] as const) {
    const plan = planLayerPasses(layers, backend);
    expect(plan.map((p) => p.slot)).toEqual(backend === "webgpu" ? ["behind", "main", "main", "dock", "above"] : ["behind", "main", "dock", "above"]);
    expect(plan[1]!.items[0]!.layer).toBe(1);
  }
  expect(planLayerPasses(layers, "webgpu")[2]).toMatchObject({ slot: "main", shaderId: "m2" });
});

test("circleInstances packs each circle's centre less origin, radius in CSS px, share and both straight-alpha colours", () => {
  const circles = { x: new Float64Array([3, 7.5]), y: new Float64Array([101, 98]), rPx: new Float32Array([4, 12.5]), rgba: new Uint32Array([0x00ff00ff, 0xff000080]), row: new Uint32Array([0, 1]) };
  const colour = (c: number) => ({ rgb: new Color(c >>> 8), alpha: (c & 255) / 255 });
  const { centre, radius, colours, share, colours2 } = circleInstances({ ...circles, share: new Float32Array([0.75, 0]), rgba2: new Uint32Array([0xff0000ff, 0x0000ffff]) }, 100, colour);
  expect([...centre]).toEqual([3, 1, 7.5, -2]);
  expect([...radius]).toEqual([4, 12.5]);
  expect([...colours]).toEqual([0, 1, 0, 1, 1, 0, 0, 128 / 255].map(Math.fround));
  expect([...share]).toEqual([0.75, 0]);
  expect([...colours2]).toEqual([1, 0, 0, 1, 0, 0, 1, 1]);
});

test("circleInstances packs circles with no share as share 1 and the first colour twice", () => {
  const circles = { x: new Float64Array([3]), y: new Float64Array([101]), rPx: new Float32Array([4]), rgba: new Uint32Array([0xff000080]), row: new Uint32Array([0]) };
  const { colours, share, colours2 } = circleInstances(circles, 100, (c) => ({ rgb: new Color(c >>> 8), alpha: (c & 255) / 255 }));
  expect([...share]).toEqual([1]);
  expect([...colours2]).toEqual([...colours]);
});

const quadsOf = (rows: number[][]): RasterQuads => {
  const keys = ["x0", "x1", "y0", "y1", "u0", "u1", "v0", "v1"] as const;
  return Object.fromEntries(keys.map((key, k) => [key, Float64Array.from(rows, (row) => row[k]!)])) as RasterQuads;
};
const rasterDraw = (w: number, h: number): NonNullable<LayerDraw["raster"]> => ({
  value: new Float32Array(w * h),
  w,
  h,
  quads: quadsOf([[0, w, 100, 101, 0, w, 0, h]]),
  lut: new Uint8Array(1024),
  scale: "sqrt",
  opacity: 1,
});

test("a layer's raster is planned first in its item: alone, beside its circles in one item, and before a shaded layer's rects in a plain pass", () => {
  const oneRect = { x0: new Float64Array([0]), x1: new Float64Array([1]), y0: new Float64Array([1]), y1: new Float64Array([2]), rgba: new Uint32Array([0xffffffff]), row: new Uint32Array([0]) };
  const oneCircle = { x: new Float64Array([0]), y: new Float64Array([1]), rPx: new Float32Array([4]), rgba: new Uint32Array([0xffffffff]), row: new Uint32Array([0]) };
  const raster = rasterDraw(2, 3);
  const layers: LayerDraw[] = [
    { id: "h", slot: "behind", band: null, shapes: {}, raster },
    { id: "b", slot: "behind", band: null, shapes: { circles: oneCircle }, raster },
    { id: "s", slot: "above", band: null, shapes: { rects: oneRect }, shader: sampleShader(1), raster },
  ];
  expect(planLayerPasses(layers, "webgpu")).toEqual([
    {
      slot: "behind",
      band: null,
      shaderId: null,
      items: [
        { layer: 0, raster: true, rects: false, segments: false, circles: false, texts: false },
        { layer: 1, raster: true, rects: false, segments: false, circles: true, texts: false },
      ],
    },
    { slot: "above", band: null, shaderId: null, items: [{ layer: 2, raster: true, rects: false, segments: false, circles: false, texts: false }] },
    { slot: "above", band: null, shaderId: "s", items: [{ layer: 2, raster: false, rects: true, segments: false, circles: false, texts: false }] },
  ]);
  expect(planLayerPasses(layers, "webgl2").at(-1)).toEqual({ slot: "above", band: null, shaderId: null, items: [{ layer: 2, raster: true, rects: true, segments: false, circles: false, texts: false }] });
});

test("a raster never shares a plain pass with another layer's shapes, so only the heat is cut at the docks", () => {
  const oneSeg = [{ x0: new Float64Array([0]), y0: new Float64Array([1]), x1: new Float64Array([1]), y1: new Float64Array([1]), rgba: new Uint32Array([0xffffffff]), row: new Uint32Array([0]) , widthPx: 1 as const }];
  const layers: LayerDraw[] = [
    { id: "l", slot: "behind", band: null, shapes: { segments: oneSeg }, shader: null },
    { id: "h", slot: "behind", band: null, shapes: {}, raster: rasterDraw(2, 3) },
    { id: "l2", slot: "behind", band: null, shapes: { segments: oneSeg }, shader: null },
  ];
  const none = { raster: false, rects: false, segments: false, circles: false, texts: false };
  expect(planLayerPasses(layers, "webgl2")).toEqual([
    { slot: "behind", band: null, shaderId: null, items: [{ ...none, layer: 0, segments: true }] },
    { slot: "behind", band: null, shaderId: null, items: [{ ...none, layer: 1, raster: true }] },
    { slot: "behind", band: null, shaderId: null, items: [{ ...none, layer: 2, segments: true }] },
  ]);
});

test("rasterInstances packs each quad's x span and y span less origin, and its texel span", () => {
  const { span, texel } = rasterInstances(quadsOf([[3, 9.5, 101, 104, 0, 6, 0, 32], [9.5, 12, 98, 97, 6, 8, 32, 40]]), 100);
  expect([...span]).toEqual([3, 9.5, 1, 4, 9.5, 12, -2, -3]);
  expect([...texel]).toEqual([0, 6, 0, 32, 6, 8, 32, 40]);
});

test("the shader's ramp index is ramp.ts's entry: nothing for no size or not recorded, the floor at or under the lower cut-off, the last tenth over the upper, on every scale", () => {
  const sizes = [-1, 0, 0.5, 2, 3, 7.25, 10, 99.5, 100, 250, 1e6];
  for (const scale of ["linear", "sqrt", "log"] as const)
    for (const [lo, hi, top] of [
      [0, 100, 100],
      [2, 100, 1e6],
      [3, 3, 3],
      [3, 3, 250],
      [0.5, 250, 1000],
    ] as const)
      for (const v of sizes) expect([scale, lo, hi, top, v, rasterEntry(v, lo, hi, top, scale)]).toEqual([scale, lo, hi, top, v, entry(v, lo, hi, top, scale)]);
});

test("a size that grew draws its entry plus the step, capped at 255", () => {
  const [e, ep] = [rasterEntry(60, 0, 100, 100, "linear"), rasterEntry(40, 0, 100, 100, "linear")];
  expect(rasterEntry(60, 0, 100, 100, "linear", 40)).toBe(e + (e - ep));
  expect(rasterEntry(100, 0, 100, 1000, "linear", 1)).toBe(255);
});

test("one that shrank draws under its entry, floored at 0", () => {
  const [e, ep] = [rasterEntry(40, 0, 100, 100, "linear"), rasterEntry(60, 0, 100, 100, "linear")];
  expect(rasterEntry(40, 0, 100, 100, "linear", 60)).toBe(e - (ep - e));
  expect(rasterEntry(10, 0, 100, 1000, "linear", 1000)).toBe(0);
});

test("a level new on an empty cell draws twice its entry", () => {
  for (const scale of ["linear", "sqrt", "log"] as const) {
    const e = rasterEntry(5, 0, 100, 100, scale);
    expect([scale, e < 128, rasterEntry(5, 0, 100, 100, scale, 0)]).toEqual([scale, true, 2 * e]);
  }
});

test("after a not-recorded or out-of-book cell there is no emphasis", () => {
  for (const prev of [NOT_RECORDED, OUT_OF_BOOK]) expect(rasterEntry(30, 0, 100, 100, "log", prev)).toBe(rasterEntry(30, 0, 100, 100, "log"));
});

test("rasterColumns lifts columns first..last of a row-major raster, row by row, for writeRaster's copy", () => {
  const value = Float32Array.from({ length: 4 * 3 }, (_, i) => i); // w 4, h 3
  expect([...rasterColumns(value, 4, 3, 1, 2)]).toEqual([1, 2, 5, 6, 9, 10]);
  expect([...rasterColumns(value, 4, 3, 3, 3)]).toEqual([3, 7, 11]);
});

test("WebGL2 refuses to build the shade material; WebGPU wires every wrapper parameter", () => {
  const shared = {
    perIndex: uniform(10),
    pxPerPrice: uniform(2),
    dprPx: uniform(2),
    tokens: {
      up: uniform(new Vector4(0, 1, 0, 1)),
      down: uniform(new Vector4(1, 0, 0, 1)),
      ink: uniform(new Vector4(1, 1, 1, 1)),
      accent: uniform(new Vector4(1, 0.8, 0, 1)),
      muted: uniform(new Vector4(0.4, 0.4, 0.4, 1)),
    },
  };
  expect(buildShadeMaterial("webgl2", PROFILE_MODULE, { s_opacity: 0.75, s_buckets: 1 }, "dock", 125, shared)).toBeNull();

  const built = buildShadeMaterial("webgpu", PROFILE_MODULE, { s_opacity: 0.75, s_buckets: 1 }, "dock", 125, shared);
  expect(built).not.toBeNull();
  expect(built!.material).toBeInstanceOf(MeshBasicNodeMaterial);
  expect([built!.material.transparent, built!.material.depthTest, built!.material.depthWrite]).toEqual([true, false, false]);
  expect(built!.styleUniforms.get("s_opacity")?.value).toBe(0.75);
  expect(built!.styleUniforms.get("s_buckets")?.value).toBe(1);
  expect(built!.dockWidth.value).toBe(125);
  const params = (built!.material.colorNode as unknown as { parameters: Record<string, unknown> }).parameters;
  expect(Object.keys(params).sort()).toEqual(
    [...PROFILE_FIELDS.map((f) => `r_${f}`), "s_opacity", "s_buckets", "quv", "size_px", "t", "base", "up", "down", "ink", "accent", "muted"].sort(),
  );
});

test("the material reads t and each r_<field> from the packed lane that holds it", () => {
  const row = ["a", "b", "c", "d", "e"];
  const module: ShaderModule = { ...PROFILE_MODULE, row };
  const rects = { x0: new Float64Array([0, 1]), x1: new Float64Array([1, 2]), y0: new Float64Array([1, 1]), y1: new Float64Array([2, 3]), rgba: new Uint32Array(2), row: new Uint32Array([0, 1]) };
  const shader: LayerShader = {
    module,
    attributes: Object.fromEntries(row.map((f, k) => [`r_${f}`, Float32Array.from([(k + 1) * 10, (k + 1) * 10 + 5])])),
    t: Float32Array.from([0.25, 0.75]),
    style: {},
  };
  const geometry = new PlaneGeometry(1, 1);
  attachShadeAttributes(geometry, rects, shader);
  const shared = { perIndex: uniform(10), pxPerPrice: uniform(2), dprPx: uniform(2), tokens: { up: uniform(new Vector4()), down: uniform(new Vector4()), ink: uniform(new Vector4()), accent: uniform(new Vector4()), muted: uniform(new Vector4()) } };
  const built = buildShadeMaterial("webgpu", module, {}, "above", null, shared)!;
  const params = (built.material.colorNode as unknown as { parameters: Record<string, unknown> }).parameters;
  // A swizzle of a varying of a shade_<g> attribute: its lane is the swizzle, its group the attribute's name.
  const lane = (param: unknown) => {
    const swizzle = param as { components: string; node: unknown };
    let at = swizzle.node as { node?: unknown; _attributeName?: string };
    while (at._attributeName === undefined) at = at.node as typeof at;
    const data = geometry.getAttribute(at._attributeName) as InterleavedBufferAttribute;
    return [0, 1].map((i) => data.getComponent(i, "xyzw".indexOf(swizzle.components)));
  };
  expect(lane(params.t)).toEqual([0.25, 0.75]);
  expect(lane(params.r_a)).toEqual([10, 15]);
  expect(lane(params.r_d)).toEqual([40, 45]);
  expect(lane(params.r_e)).toEqual([50, 55]);
});

test("a shader pass renders inside a validation error scope and routes its errors to onShaderError", async () => {
  const log: string[] = [];
  const errors: [string, string][] = [];
  const okDevice = {
    pushErrorScope(filter: "validation") {
      log.push(`push:${filter}`);
    },
    async popErrorScope() {
      log.push("pop");
      return { message: "bad shader" };
    },
  };
  const ok = runShaderPass(
    "gex.profile",
    { device: okDevice, isDisposed: () => false, onError: (id, msg) => errors.push([id, msg]) },
    () => {
      log.push("render");
    },
  );
  expect(ok).toBe(true);
  await Promise.resolve();
  expect(log).toEqual(["push:validation", "render", "pop"]);
  expect(errors).toEqual([["gex.profile", "bad shader"]]);

  // A synchronous throw still pops the error scope and reports the error.
  const thrown = runShaderPass(
    "gex.bad",
    { device: { pushErrorScope: () => log.push("push2"), popErrorScope: async () => (log.push("pop2"), null) }, isDisposed: () => false, onError: (id, msg) => errors.push([id, msg]) },
    () => {
      throw new Error("parse boom");
    },
  );
  expect(thrown).toBe(false);
  await Promise.resolve();
  expect(log).toContain("pop2");
  expect(errors[1]).toEqual(["gex.bad", "parse boom"]);
});

test("a pass is timed from the later of its own start and the end of the render before it, output pass included", () => {
  const ns = (ms: number) => BigInt(Math.round(ms * 1e6));
  // A frame on Metal at 2560x1440@2, as measured: each render's pass and output pass start with the frame and end behind the one before.
  const tiled = new BigUint64Array([0, 0.26, 0.26, 0.85, 0.26, 1.9, 0.26, 2.42, 0.33, 3.34, 0.33, 3.87, 0.33, 4.78, 0.39, 4.78].map(ns));
  expect(passMs(tiled, 3)).toBeCloseTo(0.91, 6);
  // An idle GPU, after a render whose output pass wrote nothing this frame.
  const idle = new BigUint64Array([0, 0.2, 0, 0, 5, 5.5, 5.5, 5.6].map(ns));
  expect(passMs(idle, 1)).toBeCloseTo(0.5, 6);
  expect(passMs(idle, 0)).toBeCloseTo(0.2, 6);
});

test("three hands a pass's descriptor where the chart writes its timestamps", () => {
  const set = {} as GPUQuerySet;
  const begun = (next: number | null) => {
    let writes: unknown;
    const encoder = { beginComputePass: (pass: { timestampWrites?: unknown }) => void (writes = pass.timestampWrites) };
    const backend = { get: () => ({}), device: { createCommandEncoder: () => encoder }, initTimestampQuery: stamper(set, () => next) };
    (WebGPUBackend.prototype as unknown as { beginCompute(group: object): void }).beginCompute.call(backend, { id: 1 });
    return writes;
  };
  expect(begun(3)).toEqual({ querySet: set, beginningOfPassWriteIndex: 6, endOfPassWriteIndex: 7 });
  expect(begun(null)).toBeUndefined();
});

test("a disc is lit as a sphere: its centre lighter than its rim, the glint up and left lighter than the centre, the lower right rim darkest", () => {
  // A mid-tone channel, as a wedge's colour is: lit, then mixed toward white by the glint.
  const seen = (x: number, y: number) => {
    const { lit, glint } = sphereShade(x, y);
    return 0.5 * lit * (1 - glint) + glint;
  };
  expect(seen(0, 0)).toBeGreaterThan(seen(1, 0));
  expect(seen(0, 0)).toBeGreaterThan(seen(0, -1));
  expect(seen(-0.38, 0.42)).toBeGreaterThan(seen(0, 0));
  expect(seen(0.7, -0.7)).toBeLessThan(seen(-0.7, 0.7));
});

test("a line made before its first points already carries the instance attributes its shader reads", () => {
  const { attributes } = emptyLine(new Line2NodeMaterial()).geometry;
  expect([attributes.instanceStart?.count, attributes.instanceEnd?.count]).toEqual([0, 0]);
});

/** three's own upload of `data`, onto an array for the GPU's buffer. */
function uploader(data: InstancedBufferAttribute) {
  let held = new Float32Array();
  const gl = {
    bindBuffer() {},
    createBuffer: () => ({}),
    bufferData: (_: number, array: Float32Array) => void (held = array.slice()),
    bufferSubData: (_: number, at: number, array: Float32Array, from = 0, n = array.length - from) => held.set(array.subarray(from, from + n), at / 4),
  };
  const kept = new Map<object, object>();
  const get = (one: object) => kept.get(one) ?? kept.set(one, {}).get(one)!;
  const set = (one: object, value: object) => void kept.set(one, value);
  const upload = new WebGLAttributeUtils({ gl, get, set, getBufferAttribute: (one: object) => one, extensions: { has: () => false } });
  upload.createAttribute(data, 1);
  return { frame: () => upload.updateAttribute(data), held: () => [...held] };
}

test("bars written whole all reach the GPU beside a tick of one, whichever came first and on whichever side of a frame", () => {
  const write = (data: InstancedBufferAttribute, values: number[]) => data.array.set(values);
  for (const order of ["tick, frame, whole", "tick, whole", "whole, tick"]) {
    const data = new InstancedBufferAttribute(new Float32Array([1, 2, 3, 0, 0, 0]), 1);
    if (order === "tick, frame, whole") sendPart(data, 2, 1);
    const gpu = uploader(data);
    if (order === "tick, whole") sendPart(data, 2, 1);
    // Three older bars land before the three drawn, in the buffer's spare room.
    write(data, [7, 8, 9, 1, 2, 3]);
    sendWhole(data);
    if (order === "whole, tick") {
      write(data, [7, 8, 9, 1, 2, 4]);
      sendPart(data, 5, 1);
    }
    gpu.frame();
    expect([order, ...gpu.held()]).toEqual([order, 7, 8, 9, 1, 2, order === "whole, tick" ? 4 : 3]);
    expect(data.updateRanges).toEqual([]);
  }
});

test("a mesh no frame draws keeps one range for a bar's ticks, however many", () => {
  const data = new InstancedBufferAttribute(new Float32Array(32), 16);
  for (let k = 0; k < 1000; k++) sendPart(data, 16, 16);
  expect(data.updateRanges).toEqual([{ start: 16, count: 16 }]);
});
