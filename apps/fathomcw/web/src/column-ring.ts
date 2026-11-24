/** Fixed spectrogram history. New columns overwrite the oldest. No array concat. */
export class ColumnRing {
  bins = 0
  capacity = 1
  private data = new Uint8Array(0)
  private origin = 0
  private count = 0

  clear() {
    this.origin = 0
    this.count = 0
  }

  reset(bins: number, capacity: number) {
    const nextBins = Math.max(1, bins)
    const nextCap = Math.max(1, Math.round(capacity))
    if (nextBins === this.bins && nextCap === this.capacity && this.data.length === nextCap * nextBins) return
    this.bins = nextBins
    this.capacity = nextCap
    this.data = new Uint8Array(nextCap * nextBins)
    this.origin = 0
    this.count = 0
  }

  get length() {
    return this.count
  }

  /** Append flattened columns. Returns how many columns were stored. */
  push(flat: ArrayLike<number>, stride = 1): number {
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
      for (let bin = 0; bin < this.bins; bin += 1) this.data[dest + bin] = flat[src + bin] ?? 0
      stored += 1
    }
    return stored
  }

  /** Oldest column first, for the painter. */
  snapshot(): Uint8Array {
    const out = new Uint8Array(this.count * this.bins)
    for (let column = 0; column < this.count; column += 1) {
      const src = ((this.origin + column) % this.capacity) * this.bins
      out.set(this.data.subarray(src, src + this.bins), column * this.bins)
    }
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
) {
  const cap = Math.max(1, Math.round(history))
  if (ring.bins !== bins || ring.capacity !== cap) {
    const kept = !replace && ring.bins === bins ? ring.snapshot() : null
    ring.reset(bins, cap)
    if (kept) ring.push(kept)
  } else if (replace) ring.clear()
  return ring.push(flat, speed)
}
