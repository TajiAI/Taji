// A CSS colour as a renderer holds it, shared by the chart's renderer, the line drawings (`art/art.ts`) and the exchange.
import { Color, ColorManagement, SRGBColorSpace } from "three/webgpu";
import { DisplayP3ColorSpace, DisplayP3ColorSpaceImpl, LinearDisplayP3ColorSpace, LinearDisplayP3ColorSpaceImpl } from "three/addons/math/ColorSpaces.js";
import { vivid } from "../vivid";
import { resolveColor } from "./color";

ColorManagement.define({ [DisplayP3ColorSpace]: DisplayP3ColorSpaceImpl, [LinearDisplayP3ColorSpace]: LinearDisplayP3ColorSpaceImpl });

/**
 * A CSS colour as a renderer holds it: linear sRGB, or for a Display-P3 canvas (`p3`) its `vivid` form in linear Display-P3. three floors
 * every material's output at 0 in its working space, linear sRGB, which would clip a P3 colour outside sRGB;
 * linear-P3 numbers it survives, and the sRGB output's transfer alone (no gamut matrix) encodes it as P3.
 */
export function colorOf(css: string, p3: boolean, canvas?: CanvasRenderingContext2D): Color {
  const { r, g, b, space } = resolveColor(p3 ? vivid(css) : css, p3 ? "display-p3" : "srgb", canvas);
  const color = new Color().setRGB(r, g, b, space === "display-p3" ? DisplayP3ColorSpace : SRGBColorSpace);
  return p3 ? ColorManagement.workingToColorSpace(color, LinearDisplayP3ColorSpace) : color;
}
