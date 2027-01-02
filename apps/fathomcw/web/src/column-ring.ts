/** Byte range of a column in dBFS when the source gives none: 46 dB above noise. */
export const LEGACY_RANGE: [number, number] = [-106, -60]

/**
 * Fixed spectrogram history. New columns overwrite the oldest. No array concat.
 * Each column keeps the dBFS of its byte 0 and byte 255.
 */
export class ColumnRing {
  bins = 0
  capacity = 1
  private data = new Uint8Array(0)
  private lows = new Float32Array(0)
  private highs = new Float32Array(0)
  private times = new Float64Array(0)
  /** Bins each line still has to move, done when it is read. A retune then costs little however many lines are kept. */
  private lags = new Int32Array(0)
  private origin = 0
  private count = 0
  /** Columns pushed since the last reset, clear or shift. */
  written = 0
  /** Bumped whenever stored columns change other than by a push. */
  epoch = 0

  clear() {
    this.origin = 0
    this.count = 0
    this.written = 0
    this.epoch += 1
  }

  reset(bins: number, capacity: number) {
    const nextBins = Math.max(1, bins)
    const nextCap = Math.max(1, Math.round(capacity))
    if (nextBins === this.bins && nextCap === this.capacity && this.data.length === nextCap * nextBins) return
    this.bins = nextBins
    this.capacity = nextCap
    this.data = new Uint8Array(nextCap * nextBins)
    this.lows = new Float32Array(nextCap)
    this.highs = new Float32Array(nextCap)
    this.times = new Float64Array(nextCap)
    this.lags = new Int32Array(nextCap)
    this.origin = 0
    this.count = 0
    this.written = 0
    this.epoch += 1
  }

  get length() {
    return this.count
  }

  /** Column `t`, oldest first. A view: copy it before keeping it. */
  row(t: number): Uint8Array {
    const line = (this.origin + t) % this.capacity
    const at = line * this.bins
    const row = this.data.subarray(at, at + this.bins)
    const step = this.lags[line]
    if (step !== 0) {
      this.lags[line] = 0
      if (Math.abs(step) >= this.bins) row.fill(0)
      else if (step > 0) {
        row.copyWithin(step, 0, this.bins - step)
        row.fill(0, 0, step)
      } else {
        row.copyWithin(0, -step, this.bins)
        row.fill(0, this.bins + step, this.bins)
      }
    }
    return row
  }

  /** When column `t` came, milliseconds since 1970. */
  time(t: number): number {
    return this.times[(this.origin + t) % this.capacity]
  }

  /** dBFS of column `t`'s byte 0 and byte 255. */
  range(t: number): [number, number] {
    const at = (this.origin + t) % this.capacity
    return [this.lows[at], this.highs[at]]
  }

  /** Append flattened columns. Returns how many columns were stored. */
  push(flat: ArrayLike<number>, stride = 1, range: [number, number] = LEGACY_RANGE, now = Date.now()): number {
    if (this.bins === 0) return 0
    const step = Math.max(1, Math.round(stride))
    const incoming = Math.floor(flat.length / this.bins)
    let stored = 0
    for (let column = 0; column < incoming; column += step) {
      const write = this.count < this.capacity ? this.count : this.origin
      if (this.count < this.capacity) this.count += 1
      else this.origin = (this.origin + 1) % this.capacity
      const dest = write * this.bins
      const src = column * this.bins
      if (flat instanceof Uint8Array) this.data.set(flat.subarray(src, src + this.bins), dest)
      else for (let bin = 0; bin < this.bins; bin += 1) this.data[dest + bin] = flat[src + bin] ?? 0
      this.lows[write] = range[0]
      this.highs[write] = range[1]
      this.times[write] = now
      this.lags[write] = 0
      stored += 1
    }
    this.written += stored
    return stored
  }

  /**
   * Move every stored column `by` bins toward higher bins (negative: lower).
   * Bins that slide in from the edge are empty. A retune uses this so old
   * traces stay lined up with the stations that made them.
   */
  shift(by: number) {
    const step = Math.round(by)
    if (step === 0 || this.count === 0) return
    if (Math.abs(step) >= this.bins) {
      this.clear()
      return
    }
    this.epoch += 1
    for (let column = 0; column < this.count; column += 1) this.lags[(this.origin + column) % this.capacity] += step
  }

  /** Copy of every column with its range, oldest first. */
  saved(): { flat: Uint8Array; ranges: [number, number][]; times: number[] } {
    const ranges: [number, number][] = []
    for (let t = 0; t < this.count; t += 1) ranges.push(this.range(t))
    return { flat: this.snapshot(), ranges, times: Array.from(ranges, (_, t) => this.time(t)) }
  }

  /** Copy of the newest `n` columns, oldest first. */
  recent(n: number): Uint8Array {
    const take = Math.max(0, Math.min(this.count, Math.round(n)))
    const out = new Uint8Array(take * this.bins)
    for (let k = 0; k < take; k += 1) out.set(this.row(this.count - take + k), k * this.bins)
    return out
  }

  /** Byte ranges of the newest `n` columns, oldest first. */
  recentRanges(n: number): [number, number][] {
    const take = Math.max(0, Math.min(this.count, Math.round(n)))
    const out: [number, number][] = []
    for (let k = 0; k < take; k += 1) out.push(this.range(this.count - take + k))
    return out
  }

  /** Oldest column first. */
  snapshot(): Uint8Array {
    const out = new Uint8Array(this.count * this.bins)
    for (let column = 0; column < this.count; column += 1) out.set(this.row(column), column * this.bins)
    return out
  }
}

/** Append columns, keeping a fixed history. `replace` starts a new passband. */
export function absorbColumns(
  ring: ColumnRing,
  bins: number,
  history: number,
  flat: ArrayLike<number>,
  speed: number,
  replace: boolean,
  range: [number, number] = LEGACY_RANGE,
) {
  const cap = Math.max(1, Math.round(history))
  if (ring.bins !== bins || ring.capacity !== cap) {
    const kept = !replace && ring.bins === bins ? ring.saved() : null
    ring.reset(bins, cap)
    if (kept) {
      const from = Math.max(0, kept.ranges.length - cap)
      for (let t = from; t < kept.ranges.length; t += 1) ring.push(kept.flat.subarray(t * bins, (t + 1) * bins), 1, kept.ranges[t], kept.times[t])
    }
  } else if (replace) ring.clear()
  return ring.push(flat, speed, range)
}

/**
 * Bins to slide the waterfall after the dial moves from `fromKhz` to `toKhz`.
 * `rfSign` is +1 when a higher audio offset means a higher RF (CW, USB, IQ)
 * and -1 when it means a lower one (CW-R, LSB).
 */
export function retuneShiftBins(fromKhz: number, toKhz: number, binHz: number, rfSign: number) {
  if (!Number.isFinite(fromKhz) || !Number.isFinite(toKhz) || !(binHz > 0)) return 0
  const deltaHz = (toKhz - fromKhz) * 1000
  if (Math.abs(deltaHz) < 0.5) return 0
  return Math.round((-deltaHz * (rfSign < 0 ? -1 : 1)) / binHz)
}
