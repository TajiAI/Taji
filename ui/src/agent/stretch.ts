/**
 * Pitch-preserving time-stretch by WSOLA: frames of `SEQUENCE` are laid end to end, each cross-faded over
 * `OVERLAP` into what followed the last frame in the source, its start sought within `SEEK` for the offset
 * that best continues it. The source advances by a frame's output length times `speed`.
 */

const SEQUENCE = 0.04;
const SEEK = 0.015;
const OVERLAP = 0.008;

export class Stretch {
  speed = 1;
  private readonly sequence: number;
  private readonly seek: number;
  private readonly overlap: number;
  private buf = new Float32Array(0);
  /** Source index of `buf[0]`; every position below is a source index. */
  private start = 0;
  private end = 0;
  /** The next sample to copy at speed 1, else the nominal start of the next frame. */
  private read = 0;
  /** Where the source continues the last frame: its next `overlap` samples fade into the next frame. -1 for none. */
  private tail = -1;
  private counted = 0;
  private readonly frame: Float32Array;
  private pending = 0;
  private at = 0;

  constructor(hz: number) {
    this.sequence = Math.round(hz * SEQUENCE);
    this.seek = Math.round(hz * SEEK);
    this.overlap = Math.round(hz * OVERLAP);
    this.frame = new Float32Array(this.sequence - this.overlap);
  }

  push(samples: Float32Array): void {
    const keep = Math.min(Math.floor(this.read), this.tail < 0 ? Infinity : this.tail, this.end);
    const live = this.end - keep;
    const from = keep - this.start;
    if (live + samples.length > this.buf.length) {
      const grown = new Float32Array(Math.max(2 * this.buf.length, live + samples.length));
      grown.set(this.buf.subarray(from, from + live));
      this.buf = grown;
    } else {
      this.buf.copyWithin(0, from, from + live);
    }
    this.start = keep;
    this.buf.set(samples, live);
    this.end += samples.length;
  }

  /** Fills `out`, silence past what was pushed, and returns the source samples consumed. */
  pull(out: Float32Array): number {
    let i = 0;
    while (i < out.length) {
      if (this.at < this.pending) {
        const n = Math.min(out.length - i, this.pending - this.at);
        out.set(this.frame.subarray(this.at, this.at + n), i);
        this.at += n;
        i += n;
      } else if (this.speed !== 1 && this.end - Math.floor(this.read) >= this.sequence + this.seek) {
        this.stretch();
      } else {
        // Speed 1, or too little source for a frame: the source plays on from where the last frame left it.
        if (this.tail >= 0) {
          this.read = this.tail;
          this.tail = -1;
        }
        const n = Math.min(out.length - i, this.end - this.read);
        if (n === 0) break;
        const from = this.read - this.start;
        out.set(this.buf.subarray(from, from + n), i);
        this.read += n;
        i += n;
      }
    }
    out.fill(0, i);
    // A switch to speed 1 resumes at the tail, a little behind the nominal read: nothing is counted twice.
    const played = Math.max(this.counted, Math.floor(this.read));
    const consumed = played - this.counted;
    this.counted = played;
    return consumed;
  }

  clear(): void {
    this.start = this.end = this.read = this.counted = 0;
    this.tail = -1;
    this.pending = this.at = 0;
  }

  private stretch() {
    const base = Math.floor(this.read) - this.start;
    const tail = this.tail - this.start;
    const length = this.frame.length;
    let s = base;
    if (this.tail >= 0) {
      s += this.best(tail, base);
      for (let j = 0; j < this.overlap; j++) {
        const w = j / this.overlap;
        this.frame[j] = this.buf[tail + j]! * (1 - w) + this.buf[s + j]! * w;
      }
      this.frame.set(this.buf.subarray(s + this.overlap, s + length), this.overlap);
    } else {
      this.frame.set(this.buf.subarray(s, s + length));
    }
    this.tail = this.start + s + length;
    this.read += length * this.speed;
    this.pending = length;
    this.at = 0;
  }

  /** The offset within the seek window whose next `overlap` samples best match the tail, by normalised correlation. */
  private best(tail: number, base: number): number {
    let best = 0;
    let score = -Infinity;
    for (let k = 0; k < this.seek; k++) {
      let dot = 0;
      let energy = 1e-9;
      for (let j = 0; j < this.overlap; j++) {
        const x = this.buf[base + k + j]!;
        dot += this.buf[tail + j]! * x;
        energy += x * x;
      }
      const c = dot / Math.sqrt(energy);
      if (c > score) {
        score = c;
        best = k;
      }
    }
    return best;
  }
}

/** Linear interpolation from `from` to `to` hertz, streamed one sample late: frame k sounds at source k·from/to − 1. */
export class Resample {
  /** Source samples per output frame. */
  private readonly step: number;
  // The interpolation runs between `prev` and `next`, `pos` of the way from one to the other.
  private prev = 0;
  private next = 0;
  private pos = 1;

  constructor(from: number, to: number) {
    this.step = from / to;
  }

  /** The source samples the next `frames` frames read, counted by `run`'s own arithmetic so rounding never differs. */
  need(frames: number): number {
    let need = 0;
    for (let i = 0, p = this.pos; i < frames; i++, p += this.step) for (; p >= 1; p -= 1) need++;
    return need;
  }

  /** Fills `out` from `source`, whose length is `need(out.length)`. */
  run(source: Float32Array, out: Float32Array): void {
    let at = 0;
    for (let i = 0; i < out.length; i++) {
      for (; this.pos >= 1; this.pos -= 1) {
        this.prev = this.next;
        this.next = source[at++]!;
      }
      out[i] = this.prev + (this.next - this.prev) * this.pos;
      this.pos += this.step;
    }
  }

  clear(): void {
    this.prev = this.next = 0;
    this.pos = 1;
  }
}

export type Report = { id: string; ms: number; level: number } | { cleared: { id: string | null; ms: number } };
/** An utterance's source samples: those still queued, and those played. */
type Utterance = { id: string; left: number; done: number };

/**
 * The voice's player, the playback worklet's whole DSP: utterances' PCM s16le at `hz`, through `Stretch`, resampled
 * to `rate`. Reports `{id, ms, level}` every 40 ms while anything plays, `ms` the source milliseconds of utterance
 * `id` played; on `clear`, ramps to silence over 20 ms, drops the queue and reports `{cleared: {id, ms}}`.
 */
export class Player {
  private readonly stretch: Stretch;
  private readonly resample: Resample;
  private stage = new Float32Array(0);
  private queue: Utterance[] = [];
  private current: Utterance | null = null;
  private readonly window: number;
  private frames = 0;
  private energy = 0;
  private busy = false;
  private readonly rampLength: number;
  /** Frames left of the ramp to silence, -1 when not clearing. */
  private ramp = -1;
  /** Audio that arrives while ramping belongs after the clear. */
  private held: { id: string; pcm: Uint8Array }[] = [];

  constructor(
    private readonly hz: number,
    rate: number,
    private readonly post: (report: Report) => void,
  ) {
    this.stretch = new Stretch(hz);
    this.resample = new Resample(hz, rate);
    this.window = Math.round(rate * 0.04);
    this.rampLength = Math.round(rate * 0.02);
  }

  /** Applies at once, to what is queued too. */
  set speed(speed: number) {
    this.stretch.speed = speed;
  }

  audio(id: string, pcm: Uint8Array): void {
    if (this.ramp >= 0) {
      this.held.push({ id, pcm });
      return;
    }
    const view = new DataView(pcm.buffer, pcm.byteOffset, pcm.byteLength);
    const samples = new Float32Array(pcm.byteLength >> 1);
    for (let i = 0; i < samples.length; i++) samples[i] = view.getInt16(i * 2, true) / 0x8000;
    // An utterance played through to a gap is still `current`: its next chunk continues its count.
    const last = this.queue.at(-1) ?? this.current;
    if (last?.id === id) {
      last.left += samples.length;
      if (this.queue.length === 0) this.queue.push(last);
    } else this.queue.push({ id, left: samples.length, done: 0 });
    this.stretch.push(samples);
    this.busy = true;
  }

  clear(): void {
    if (this.ramp < 0) this.ramp = this.rampLength;
  }

  render(out: Float32Array): void {
    const need = this.resample.need(out.length);
    if (need > this.stage.length) this.stage = new Float32Array(need);
    const stage = this.stage.subarray(0, need);
    this.played(this.stretch.pull(stage));
    this.resample.run(stage, out);
    for (let i = 0; i < out.length; i++) {
      if (this.ramp >= 0) {
        out[i]! *= this.ramp / this.rampLength;
        if (this.ramp > 0) this.ramp--;
      }
      this.energy += out[i]! * out[i]!;
    }
    if (this.ramp === 0) this.drop();
    this.frames += out.length;
    if (this.frames >= this.window) this.report();
  }

  /** Counts `consumed` source samples against the queue, oldest utterance first. */
  private played(consumed: number) {
    while (consumed > 0 && this.queue.length > 0) {
      const head = this.queue[0]!;
      const take = Math.min(consumed, head.left);
      head.left -= take;
      head.done += take;
      consumed -= take;
      this.current = head;
      if (head.left === 0) this.queue.shift();
    }
  }

  private ms(utterance: Utterance): number {
    return Math.round((utterance.done / this.hz) * 1000);
  }

  private report() {
    const level = Math.sqrt(this.energy / this.frames);
    if ((this.busy || level > 0) && this.current) this.post({ id: this.current.id, ms: this.ms(this.current), level });
    this.busy = this.queue.length > 0;
    this.frames = 0;
    this.energy = 0;
  }

  private drop() {
    this.post({ cleared: { id: this.current?.id ?? null, ms: this.current ? this.ms(this.current) : 0 } });
    this.stretch.clear();
    this.resample.clear();
    this.queue = [];
    this.current = null;
    this.ramp = -1;
    this.busy = false;
    const held = this.held;
    this.held = [];
    for (const { id, pcm } of held) this.audio(id, pcm);
  }
}
