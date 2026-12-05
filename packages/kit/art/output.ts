import { context, sRGBTransferOETF, vec4 } from "three/tsl";
import { LinearSRGBColorSpace, type Node, type Renderer } from "three/webgpu";

/** Draw straight to the canvas, sRGB-encoding in each material: no half-float target, no output pass per render. */
export function directOutput(renderer: Renderer): void {
  renderer.outputColorSpace = LinearSRGBColorSpace;
  renderer.contextNode = context({ getOutput: (c: Node<"vec4">) => vec4(sRGBTransferOETF(c.rgb) as Node<"vec3">, c.a) });
}
