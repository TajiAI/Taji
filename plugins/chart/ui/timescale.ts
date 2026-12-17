// The pane's time scale: the window of bar indices across the plot, `left` at
// its left edge and `right` at its right, each edge free to run past the bars.
// A gesture runs start, to and end on it; the start window is held here. Pure: no DOM.

/** The default frame's px a bar at any plot width. */
export const DEFAULT_SPACING = 6;
/** Empty bars after the last one in the default frame, a 63 px right margin at 6 px a bar. */
export const RIGHT_PAD = 10.5;
/** The narrowest bar in px, and the widest, half the plot. */
export const MIN_SPACING = 0.5;
const maxSpacing = (w: number) => w / 2;

/**
 * The window a range of bar indices frames: a bar's slot is `i ± 0.5` about the `x` of its centre, so a range whose
 * edges are bars' own times frames both whole, not half cut at the edge. One reaching the last bar keeps the default margin.
 */
export const rangeFrame = (i0: number, i1: number, last: number): [number, number] => [i0 - 0.5, i1 >= last ? last + RIGHT_PAD : i1 + 0.5];

export class TimeScale {
  w = 1;
  count = 0;
  private left = 0;
  private right = 0;
  private start: { x: number; left: number; right: number } | null = null;
  /** The bar's width the last reset gave: the view is the default frame only at it. */
  private home = 0;
  /** Bars of empty the pan allows before bar 0 is max(the default frame's width, `room`): a session switch's frame sets it, a reset or an auto switch's zeroes it. */
  private room = 0;
  /** The px the docks cover at the plot's right: the default frame keeps the newest bar's whole slot at least this far from the edge. */
  private padPx = 0;

  /**
   * The plot's width and the bar count; the first size takes the default frame, and so does a new width on a view that
   * was it. Any other view keeps its right edge and bar's width on a new width. New bars (`carry`, an old index to its
   * time's index in them) carry the view by time, not index: a view showing the last bar stays on the newest, one back
   * in history keeps its right edge's time, and a drag held keeps its start, so older history arriving in front never
   * lands the view on the oldest bar.
   */
  size(w: number, count: number, carry?: (i: number) => number): void {
    const first = this.right === this.left;
    // A history shorter than the default frame is framed from bar 0 at the new width's bar width, not the old width's.
    const framed = !first && Math.max(w, 1) !== this.w && this.isDefault();
    const spacing = this.spacing;
    this.w = Math.max(w, 1);
    if (!first && carry && count !== this.count) this.carried(count, carry);
    this.count = count;
    if (first || framed) return this.reset();
    this.left = this.right - this.w / spacing;
    this.clamp();
  }

  /** The window's (and a held gesture's) indices moved onto `count` bars, `carry` mapping an index of the old ones. */
  private carried(count: number, carry: (i: number) => number): void {
    const last = this.last;
    const right = last >= this.left && last <= this.right ? count - 1 + (this.right - last) : carry(this.right);
    if (!Number.isFinite(right)) return;
    const n = right - this.right;
    this.left += n;
    this.right = right;
    if (this.start) this.start = { ...this.start, left: this.start.left + n, right: this.start.right + n };
  }

  get last(): number {
    return this.count - 1;
  }

  /** Px per bar. */
  get spacing(): number {
    return this.w / Math.max(this.right - this.left, 1e-9);
  }

  /** A bar index's x, its centre. */
  x(i: number): number {
    return (i - this.left) * this.spacing;
  }

  index(x: number): number {
    return this.left + x / this.spacing;
  }

  /** The indices at the plot's left and right edges. */
  window(): [number, number] {
    return [this.left, this.right];
  }

  /** The dock pad, in px, from the plot's right; a view that was the default frame takes the new one. Whether it moved the view. */
  pad(px: number): boolean {
    if (px === this.padPx) return false;
    const was = this.isDefault();
    this.padPx = px;
    if (was) this.reset();
    return was;
  }

  /** The default frame: `DEFAULT_SPACING` px a bar, `RIGHT_PAD` bars (or the dock pad, if wider) empty after the last; a shorter history from bar 0. */
  reset(): void {
    this.room = 0;
    [this.left, this.right] = this.domain();
    this.clamp();
    this.home = this.spacing;
  }

  /** Whether the view is the default frame, its bar's width and right edge: Reset chart view stays hidden until it is not. */
  isDefault(): boolean {
    return this.room === 0 && Math.abs(this.spacing - this.home) < 1e-9 * this.home && Math.abs(this.right - this.domain()[1]) < 1e-9;
  }

  /**
   * The window `[i0, i1]` across the plot. `anchored` true is a frame whose right edge is set (a session switch keeps
   * its newest bar's x): the room it leaves before bar 0 is allowed, where the clamp would shove the right edge for
   * it; false drops that room; left out (a reread's frame) keeps it.
   */
  frame(i0: number, i1: number, anchored?: boolean): void {
    if (anchored !== undefined) this.room = anchored ? Math.max(-i0, 0) : 0;
    [this.left, this.right] = [i0, i1];
    this.clamp();
  }

  /** `factor` times the bar's width, about plot x `at`, which keeps its bar. */
  zoom(factor: number, at: number): void {
    const i = this.index(at);
    const spacing = this.spaced(this.spacing * factor);
    this.left = i - at / spacing;
    this.right = this.left + this.w / spacing;
    this.clamp();
  }

  /** The bars moved right by `px`. */
  scroll(px: number): void {
    this.scrollBars(-px / this.spacing);
  }

  /** The window moved `n` bars later. */
  scrollBars(n: number): void {
    const width = this.right - this.left;
    this.left = this.held(this.left + n);
    this.right = this.left + width;
    this.clamp();
  }

  /** The window moved so the last bar sits the right margin in from the right edge, its width kept. */
  toLatest(): void {
    this.scrollBars(this.last + this.margin(this.spacing) - this.right);
  }

  /** Whether a drag (a pan, or the time axis scaled) holds the scale. */
  get gesturing(): boolean {
    return this.start !== null;
  }

  startScroll(x: number): void {
    this.start = { x, left: this.left, right: this.right };
  }

  /** The pointer at `x`: the bar under the start stays under it. */
  scrollTo(x: number): void {
    if (!this.start) return;
    const n = ((this.start.x - x) * (this.start.right - this.start.left)) / this.w;
    [this.left, this.right] = [this.start.left + n, this.start.right + n];
    this.clamp();
  }

  endScroll(): void {
    this.start = null;
  }

  startScale(x: number): void {
    this.start = { x, left: this.left, right: this.right };
  }

  /** The time axis dragged to plot x `x`: the bar under the pointer stays under it and the right edge holds. */
  scaleTo(x: number): void {
    if (!this.start) return;
    const spacing = this.spaced((this.w / (this.start.right - this.start.left)) * (Math.max(this.w - x, 1) / Math.max(this.w - this.start.x, 1)));
    [this.left, this.right] = [this.start.right - this.w / spacing, this.start.right];
    this.clamp();
  }

  endScale(): void {
    this.start = null;
  }

  /**
   * `added` bars after the last: a window showing the last bar moves with
   * them; one back in history holds still. A drag held moves its start with the window, so its next move does not snap back.
   */
  append(added: number): void {
    const shown = this.last >= this.left && this.last <= this.right;
    const right = this.right;
    this.count += added;
    if (shown) this.scrollBars(added);
    else this.clamp();
    const n = this.right - right;
    if (this.start && n) this.start = { ...this.start, left: this.start.left + n, right: this.start.right + n };
  }

  /** Empty bars after the last at `spacing` px a bar: `RIGHT_PAD`, or the dock pad and half a bar (the last bar's slot past its centre) where wider. */
  private margin(spacing: number): number {
    return Math.max(RIGHT_PAD, this.padPx > 0 ? this.padPx / spacing + 0.5 : 0);
  }

  /** The default frame's index domain, whose width is also the pan's room before bar 0. */
  private domain(): [number, number] {
    const end = Math.max(this.last, 1) + this.margin(DEFAULT_SPACING);
    return [Math.max(0, end - this.w / DEFAULT_SPACING), end];
  }

  private spaced(spacing: number): number {
    return Math.min(Math.max(spacing, MIN_SPACING), maxSpacing(this.w));
  }

  /**
   * A bar between half a pixel and half the plot wide, about the right edge; at most one default window of empty
   * before bar 0 (more where an anchored frame took it), and the last bar never further left than whole at the left edge; the last bar wins when they meet.
   */
  private clamp(): void {
    const spacing = this.spaced(this.spacing);
    this.left = this.right - this.w / spacing;
    const n = this.held(this.left) - this.left;
    this.left += n;
    this.right += n;
  }

  /** A left edge inside the pan's limits. */
  private held(left: number): number {
    const [d0, d1] = this.domain();
    return Math.min(Math.max(left, -Math.max(d1 - d0, this.room)), this.last - 0.5);
  }
}
