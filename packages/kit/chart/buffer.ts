// A WebGPU canvas's drawing buffer colour space and its renderer's idle loop, shared by the chart, the art and the particle morph.
import { DisplayP3ColorSpace } from "three/addons/math/ColorSpaces.js";
import { SRGBColorSpace, type WebGPURenderer } from "three/webgpu";

export type Output = { colorSpace: string; format?: string; toneMapping?: string };

/** WebGPU's canvas context, typed as far as `drawingBuffer` uses it (the DOM lib carries no WebGPU types). */
export type CanvasContext = {
  getConfiguration?(): { colorSpace?: string; format?: string; toneMapping?: { mode?: string } } | null;
  configure(config: object): void;
};

/** The canvas's drawing buffer in Display-P3 (`p3`), else sRGB; answers what the context reports. Call it after `init()`. */
export function drawingBuffer(renderer: WebGPURenderer, canvas: HTMLCanvasElement, p3: boolean): Output {
  const space = p3 ? DisplayP3ColorSpace : SRGBColorSpace;
  const backend = renderer.backend as { isWebGPUBackend?: boolean; context?: CanvasContext; gl?: WebGL2RenderingContext };
  if (!backend.isWebGPUBackend) {
    // A pane's next renderer takes over its WebGL context (`dispose`), whatever space the last one left it in.
    backend.gl!.drawingBufferColorSpace = space;
    return { colorSpace: backend.gl!.drawingBufferColorSpace };
  }
  // three configures the context, sRGB, on every resize: each configure, through this, names the space. Set on the
  // context itself, so a pane's next renderer replaces it rather than wrapping it.
  const context = canvas.getContext("webgpu") as unknown as CanvasContext;
  const configure = (Object.getPrototypeOf(context) as CanvasContext).configure;
  context.configure = (config) => configure.call(context, { ...config, colorSpace: space });
  const config = backend.context!.getConfiguration?.();
  return { colorSpace: config?.colorSpace ?? SRGBColorSpace, format: config?.format, toneMapping: config?.toneMapping?.mode };
}

/**
 * Disposes `renderer`, then loses its WebGL context if `canvas` has left the page: three 0.187 loses one only for a
 * canvas it made (`WebGLBackend.dispose`), and an unreleased context counts against Chromium's cap until the canvas is
 * collected. A canvas still in the page is React's double effect, whose next renderer takes that same context.
 */
export async function disposeRenderer(renderer: WebGPURenderer, canvas: HTMLCanvasElement): Promise<void> {
  const lose = !canvas.isConnected;
  await renderer.dispose();
  if (lose) (renderer.backend as { gl?: WebGL2RenderingContext }).gl?.getExtension("WEBGL_lose_context")?.loseContext();
}

/**
 * Stops three 0.187's animation loop, which every `render` starts and nothing stops: a settled renderer would wake the
 * page every frame and draw nothing. Call it right after a paint: that paint's frame update has already run, and the next
 * `render` starts the loop again, for one more paint.
 */
export function park(renderer: WebGPURenderer): void {
  (renderer as unknown as { _animation: { stop(): void } })._animation.stop();
}
