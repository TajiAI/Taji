import { expect, test } from "bun:test";
import { Color, SRGBColorSpace } from "three/webgpu";
import { resolveColor } from "./color";
import { colorOf } from "./colorOf";
import { vivid } from "../vivid";

/** A 1×1 2D context in `space` that paints each colour as the bytes `paints` names: what the browser's would read. */
function fakeCanvas(space: "display-p3" | "srgb", paints: Record<string, number[]>) {
  const asked: { painted: string[]; read: (string | undefined)[] } = { painted: [], read: [] };
  let style = "";
  const canvas = {
    getContextAttributes: () => ({ colorSpace: space }),
    get fillStyle() {
      return style;
    },
    set fillStyle(value: string) {
      style = value;
    },
    fillRect: () => asked.painted.push(style),
    getImageData: (_x: number, _y: number, _w: number, _h: number, settings?: { colorSpace?: string }) => {
      asked.read.push(settings?.colorSpace);
      const css = /^color\(from (.*) \S+ r g b \/ 1\)$/.exec(style)?.[1] ?? style;
      return { data: Uint8ClampedArray.from([...(paints[css] ?? [0, 0, 0]), 255]) };
    },
  };
  return { canvas: canvas as unknown as CanvasRenderingContext2D, asked };
}

test("a 6- or 3-digit hex is sRGB, parsed without painting", () => {
  const { canvas, asked } = fakeCanvas("display-p3", {});
  expect(resolveColor("#089981", "display-p3", canvas)).toEqual({ r: 8 / 255, g: 153 / 255, b: 129 / 255, space: "srgb" });
  expect(resolveColor(" #F00 ", "display-p3", canvas)).toEqual({ r: 1, g: 0, b: 0, space: "srgb" });
  expect(asked.painted).toEqual([]);
});

test("any other colour is painted opaque on the P3 canvas and read back in P3, outside sRGB unclamped", () => {
  const green = "color(display-p3 0 1 0)";
  const { canvas, asked } = fakeCanvas("display-p3", { [green]: [0, 255, 0], "oklch(70% 0.2 150)": [81, 188, 97] });
  expect(resolveColor(green, "display-p3", canvas)).toEqual({ r: 0, g: 1, b: 0, space: "display-p3" });
  expect(resolveColor("oklch(70% 0.2 150)", "display-p3", canvas)).toEqual({ r: 81 / 255, g: 188 / 255, b: 97 / 255, space: "display-p3" });
  expect(asked.painted).toEqual([`color(from ${green} display-p3 r g b / 1)`, "color(from oklch(70% 0.2 150) display-p3 r g b / 1)"]);
  expect(asked.read).toEqual(["display-p3", "display-p3"]);
});

test("a translucent colour is read at alpha 1: its channels, not black or premultiplied", () => {
  const { canvas, asked } = fakeCanvas("srgb", { "rgba(255, 0, 0, 0)": [255, 0, 0], "#08998110": [8, 153, 129] });
  expect(resolveColor("rgba(255, 0, 0, 0)", "srgb", canvas)).toEqual({ r: 1, g: 0, b: 0, space: "srgb" });
  expect(resolveColor("#08998110", "srgb", canvas)).toEqual({ r: 8 / 255, g: 153 / 255, b: 129 / 255, space: "srgb" });
  expect(asked.painted).toEqual(["color(from rgba(255, 0, 0, 0) srgb r g b / 1)", "color(from #08998110 srgb r g b / 1)"]);
});

test("a canvas without colorSpace support reads sRGB", () => {
  const mix = "color-mix(in oklch, #089981 50%, white)";
  const { canvas, asked } = fakeCanvas("srgb", { [mix]: [140, 204, 189] });
  expect(resolveColor(mix, "display-p3", canvas)).toEqual({ r: 140 / 255, g: 204 / 255, b: 189 / 255, space: "srgb" });
  expect(asked.painted).toEqual([`color(from ${mix} srgb r g b / 1)`]);
  expect(asked.read).toEqual(["srgb"]);
});

test("a colour is painted once per canvas", () => {
  const { canvas, asked } = fakeCanvas("display-p3", { red: [234, 51, 35] });
  resolveColor("red", "display-p3", canvas);
  resolveColor("red", "display-p3", canvas);
  expect(asked.painted).toHaveLength(1);
});

test("without a canvas only a hex resolves", () => {
  expect(resolveColor("#000", "srgb", null).space).toBe("srgb");
  expect(() => resolveColor("oklch(70% 0.2 150)", "srgb", null)).toThrow();
});

test("each renderer resolves on a canvas of its own space: an sRGB one never round-trips through P3", () => {
  const spaces: string[] = [];
  const bytes = { "display-p3": [68, 151, 130], srgb: [8, 153, 129] };
  const stub = {
    createElement: () => ({
      getContext: (_type: string, settings: { colorSpace: "display-p3" | "srgb" }) => {
        spaces.push(settings.colorSpace);
        return fakeCanvas(settings.colorSpace, { "rgb(8 153 129)": bytes[settings.colorSpace] }).canvas;
      },
    }),
  };
  Object.assign(globalThis, { document: stub });
  try {
    const srgb = colorOf("rgb(8 153 129)", false);
    const parsed = new Color("#089981");
    expect([srgb.r, srgb.g, srgb.b]).toEqual([parsed.r, parsed.g, parsed.b]);
    colorOf("rgb(8 153 129)", true);
    colorOf("rgb(8 153 129)", false);
    expect(spaces).toEqual(["srgb", "display-p3"]);
  } finally {
    delete (globalThis as { document?: unknown }).document;
  }
});

/** A colour's channels encoded with sRGB's transfer, as bytes: what a canvas in its space stores. */
const encoded = (c: Color) => {
  const out = new Color(c.r, c.g, c.b).getRGB({ r: 0, g: 0, b: 0 } as Color, SRGBColorSpace);
  return [out.r, out.g, out.b].map((v) => Math.round(v * 255));
};

test("an sRGB renderer holds a hex as three parses it, so an sRGB screen draws it as before", () => {
  const made = colorOf("#089981", false);
  const parsed = new Color("#089981");
  expect([made.r, made.g, made.b]).toEqual([parsed.r, parsed.g, parsed.b]);
});

test("a P3 renderer holds linear P3: a hex is resolved vivid, P3's green on 0, 255, 0, a grey as the hex it is", () => {
  const green = "color(display-p3 0 1 0)";
  const red = vivid("#f23645");
  const { canvas, asked } = fakeCanvas("display-p3", { [green]: [0, 255, 0], [red]: [223, 72, 76] });
  expect(red).toMatch(/^oklch\(/);
  expect(encoded(colorOf("#f23645", true, canvas))).toEqual([223, 72, 76]);
  expect(asked.painted).toEqual([`color(from ${red} display-p3 r g b / 1)`]);
  expect(encoded(colorOf("#808080", true))).toEqual([128, 128, 128]);
  const held = colorOf(green, true, canvas);
  expect([held.r, held.g, held.b].map((v) => Math.round(v * 1e6) / 1e6 + 0)).toEqual([0, 1, 0]);
  // in linear sRGB the same green is out of range, which the material's floor at 0 would clip
  const srgb = colorOf(green, false, canvas);
  expect(srgb.r).toBeLessThan(0);
  expect(srgb.b).toBeLessThan(0);
});
