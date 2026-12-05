import { expect, test } from "bun:test";
import { registerDom } from "../test/dom";
import { park } from "./buffer";

registerDom();

test("a painted renderer leaves no animation frame asked, however long it then sits idle", async () => {
  const { Backend, OrthographicCamera, Renderer, Scene } = await import("three/webgpu");
  const pending = new Map<number, FrameRequestCallback>();
  let asked = 0;
  const real = { ask: globalThis.requestAnimationFrame, cancel: globalThis.cancelAnimationFrame };
  globalThis.requestAnimationFrame = (run) => (pending.set(++asked, run), asked);
  globalThis.cancelAnimationFrame = (id) => void pending.delete(id);
  try {
    // The real Renderer and its real Animation; only the GPU pass is absent.
    const backend = new Proxy(new (Backend as unknown as new (parameters: object) => object)({}), { get: (target, key, self) => (key in target ? Reflect.get(target, key, self) : () => {}) });
    const renderer = new Renderer(backend as never, {});
    (renderer as unknown as { _renderScene(): void })._renderScene = () => {};
    await renderer.init();
    const paint = () => {
      renderer.render(new Scene(), new OrthographicCamera());
      park(renderer as never);
    };
    const frames = () => (renderer as unknown as { _nodes: { nodeFrame: { frameId: number } } })._nodes.nodeFrame.frameId;

    paint();
    const first = frames();
    expect(first).toBeGreaterThan(0);
    // 10 s of frames at 60 a second: none is there to run.
    for (let t = 0; t < 600; t++) for (const [id, run] of [...pending]) (pending.delete(id), run(t * 16));
    expect(asked).toBe(1);
    expect(pending.size).toBe(0);

    paint();
    expect(frames()).toBe(first + 1);
    expect(pending.size).toBe(0);
  } finally {
    Object.assign(globalThis, { requestAnimationFrame: real.ask, cancelAnimationFrame: real.cancel });
  }
});
