// The particle cloud of a morph on three: points flown from one sampled shape to another. `morph.ts` loads it with `import()`
// at a first flight, so three stays off the page's first load.
import { animate, easeInOut, transform, type AnimationPlaybackControls } from "motion/react";
import {
  clamp,
  cos,
  float,
  fract,
  instancedBufferAttribute,
  length,
  mix,
  PI,
  select,
  sin,
  smoothstep,
  uniform,
  uv,
  varying,
  vec2,
  vec3,
  vec4,
} from "three/tsl";
import { AdditiveBlending, InstancedBufferAttribute, OrthographicCamera, PointsNodeMaterial, Scene, Sprite, WebGPURenderer } from "three/webgpu";
import { disposeRenderer, drawingBuffer, park } from "../chart/buffer";

/** The cloud's alpha out and the DOM's opacity in, across the flight's last 45%. */
const handoff = transform([0.55, 1], [0, 1], { ease: easeInOut });

/** [x, y, r, g, b, a] in the band's CSS pixels. */
export type Pt = number[];

export type Cloud = {
  /** `reveal` gets the DOM's opacity each frame as the cloud hands off to it. */
  fly(from: Pt[], to: Pt[], W: number, H: number, seconds: number, reveal: (opacity: number) => void): Promise<void>;
  /** Cuts the running flight where it is. */
  stop(): void;
  dispose(): void;
};

export async function createCloud(canvas: HTMLCanvasElement, wide: boolean): Promise<Cloud> {
  const renderer = new WebGPURenderer({ canvas, antialias: false, alpha: true });
  await renderer.init();
  canvas.dataset.colorSpace = drawingBuffer(renderer, canvas, wide).colorSpace;
  renderer.setClearColor(0x000000, 0);
  const scene = new Scene();
  const camera = new OrthographicCamera(0, 1, 0, 1, -10, 10);
  const uT = uniform(0);
  const uTime = uniform(0);
  const uW = uniform(1);
  const uFade = uniform(1);
  let sprite: Sprite | null = null;
  let running: AnimationPlaybackControls | null = null;
  const t0 = performance.now();

  const draw = () => {
    uTime.value = (performance.now() - t0) / 1000;
    renderer.render(scene, camera);
    park(renderer);
  };

  return {
    fly(from, to, W, H, seconds, reveal) {
      // Pair both clouds in x order, loosely, so a point mostly travels within its own column.
      for (const cloud of [from, to]) {
        for (const p of cloud) p[7] = p[0]! + Math.random() * 60;
        cloud.sort((a, b) => a[7]! - b[7]!);
      }
      const n = Math.max(from.length, to.length, 1);
      const a = new Float32Array(n * 3);
      const b = new Float32Array(n * 3);
      const cf = new Float32Array(n * 4);
      const ct = new Float32Array(n * 4);
      const seed = new Float32Array(n);
      for (let i = 0; i < n; i++) {
        const f = from[Math.floor((i * from.length) / n)] ?? [W / 2, H / 2, 0, 0, 0, 0];
        const t = to[Math.floor((i * to.length) / n)] ?? f;
        a.set([f[0]!, f[1]!, f[6] ?? 1], i * 3);
        b.set([t[0]!, t[1]!, 1], i * 3);
        // A duplicate (where the counts differ) shares its source pixel's light.
        cf.set([f[2]!, f[3]!, f[4]!, (f[5]! * from.length) / n], i * 4);
        ct.set([t[2]!, t[3]!, t[4]!, (t[5]! * to.length) / n], i * 4);
        seed[i] = Math.random();
      }
      // An InstancedBufferAttribute, not a bare array: three 0.187 drops the instanced flag on a vec array.
      const aFrom = instancedBufferAttribute<"vec3">(new InstancedBufferAttribute(a, 3));
      const aTo = instancedBufferAttribute<"vec3">(new InstancedBufferAttribute(b, 3));
      const aSeed = instancedBufferAttribute<"float">(new InstancedBufferAttribute(seed, 1));
      // A wave sweeps left to right; each point orbits off its straight path mid-flight and lands exactly.
      const t = clamp(uT.sub(aSeed.mul(0.18)).sub(aFrom.x.div(uW).mul(0.22)).div(0.6), 0, 1);
      const k = select(t.lessThan(0.5), t.mul(t).mul(t).mul(4), float(1).sub(t.mul(-2).add(2).pow(3).div(2)));
      const s = sin(k.mul(PI));
      const ang = aSeed.mul(6.2831).add(uTime.mul(1.6)).add(k.mul(5));
      const orbit = vec2(cos(ang), sin(ang)).mul(s).mul(fract(aSeed.mul(13.7)).mul(10).add(4));
      const color = mix(instancedBufferAttribute<"vec4">(new InstancedBufferAttribute(cf, 4)), instancedBufferAttribute<"vec4">(new InstancedBufferAttribute(ct, 4)), k);
      const twinkle = sin(uTime.mul(9).add(aSeed.mul(80))).mul(0.05).add(0.95);
      const vColor = varying(vec4(color.rgb, color.a.mul(uFade).mul(twinkle)));

      const material = new PointsNodeMaterial({ transparent: true, depthTest: false, depthWrite: false, blending: AdditiveBlending });
      material.positionNode = vec3(mix(aFrom.xy, aTo.xy, k).add(orbit), 0);
      material.sizeNode = mix(aFrom.z, aTo.z, k).mul(2).mul(s.mul(0.4).add(1));
      const soft = smoothstep(0.5, 0.05, length(uv().sub(0.5)));
      material.colorNode = vec4(vColor.rgb, vColor.a.mul(soft));

      if (sprite) {
        scene.remove(sprite);
        (sprite.material as PointsNodeMaterial).dispose();
      }
      sprite = new Sprite(material);
      sprite.count = n;
      sprite.frustumCulled = false;
      scene.add(sprite);

      renderer.setPixelRatio(devicePixelRatio);
      renderer.setSize(W, H, false);
      Object.assign(camera, { left: 0, right: W, top: 0, bottom: H });
      camera.updateProjectionMatrix();
      uW.value = W;
      uT.value = 0;
      uFade.value = 1;
      running = animate(0, 1, {
        duration: seconds,
        ease: "linear",
        onUpdate: (v) => {
          const o = handoff(v);
          uT.value = v;
          uFade.value = 1 - o;
          reveal(o);
          draw();
        },
      });
      return running.finished.then(() => undefined);
    },
    stop() {
      running?.stop();
      running = null;
    },
    dispose() {
      if (sprite) (sprite.material as PointsNodeMaterial).dispose();
      void disposeRenderer(renderer, canvas);
    },
  };
}
