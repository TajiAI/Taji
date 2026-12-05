import { Player } from "./stretch";

// Runs in the AudioWorkletGlobalScope, which the DOM lib does not type.
declare const sampleRate: number;
declare class AudioWorkletProcessor {
  readonly port: MessagePort;
}
type Options = { processorOptions: { output_hz: number } };
declare function registerProcessor(name: string, processor: new (options: Options) => AudioWorkletProcessor): void;

type Message = { type: "audio"; id: string; pcm: Uint8Array } | { type: "speed"; speed: number } | { type: "clear" };

/** Plays the kernel's `audio` frames through `Player` at the context's rate; posts what `Player` reports. */
class Play extends AudioWorkletProcessor {
  private readonly player: Player;

  constructor({ processorOptions: { output_hz } }: Options) {
    super();
    this.player = new Player(output_hz, sampleRate, (report) => this.port.postMessage(report));
    this.port.onmessage = ({ data }: MessageEvent<Message>) => {
      if (data.type === "audio") this.player.audio(data.id, data.pcm);
      else if (data.type === "speed") this.player.speed = data.speed;
      else this.player.clear();
    };
  }

  process(_inputs: Float32Array[][], outputs: Float32Array[][]): boolean {
    const [first, ...rest] = outputs[0] ?? [];
    if (!first) return true;
    this.player.render(first);
    for (const channel of rest) channel.set(first);
    return true;
  }
}

registerProcessor("voice-play", Play);

export {};
