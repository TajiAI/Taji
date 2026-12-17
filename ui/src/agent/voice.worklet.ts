// Runs in the AudioWorkletGlobalScope, which the DOM lib does not type.
declare const sampleRate: number;
declare class AudioWorkletProcessor {
  readonly port: MessagePort;
}
type Options = { processorOptions: { hz: number } };
declare function registerProcessor(name: string, processor: new (options: Options) => AudioWorkletProcessor): void;

/** Posts each 40 ms of the first channel heard, resampled to `hz`, as a Float32Array, its buffer transferred. */
class Capture extends AudioWorkletProcessor {
  /** Input frames per output sample: the context runs at the device's rate. */
  private readonly step: number;
  private readonly size: number;
  private chunk: Float32Array;
  private at = 0;
  // Each output sample is the mean of the input frames since the last, a box filter against aliasing.
  private sum = 0;
  private frames = 0;
  private left: number;

  constructor({ processorOptions: { hz } }: Options) {
    super();
    this.step = sampleRate / hz;
    this.left = this.step;
    this.size = Math.round(hz * 0.04);
    this.chunk = new Float32Array(this.size);
  }

  process(inputs: Float32Array[][]): boolean {
    const channel = inputs[0]?.[0];
    if (!channel) return true;
    for (const sample of channel) {
      this.sum += sample;
      this.frames++;
      this.left--;
      if (this.left > 0) continue;
      const mean = this.sum / this.frames;
      this.sum = 0;
      this.frames = 0;
      // Below `hz` (a 16 kHz headset to a 24 kHz arm) one frame fills more than one sample.
      for (; this.left <= 0; this.left += this.step) this.push(mean);
    }
    return true;
  }

  private push(sample: number) {
    this.chunk[this.at++] = sample;
    if (this.at < this.size) return;
    // The transfer detaches `chunk`: its length reads 0 after it.
    this.port.postMessage(this.chunk, [this.chunk.buffer]);
    this.chunk = new Float32Array(this.size);
    this.at = 0;
  }
}

registerProcessor("voice-capture", Capture);

export {};
