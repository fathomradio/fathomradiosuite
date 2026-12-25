// How much of the time each frequency has a signal, from the lines of a
// waterfall, and where it is clear. It goes by RF, so tuning does not spoil it.

const BIN_HZ = 25
/** Decibels over the noise that count as a signal. */
const OVER_DB = 6
/** A line after a longer gap stands for this long only. */
const GAP_MS = 2_000

type Bin = { at: number; seen: number; busy: number }

export type Clear = { fromHz: number; toHz: number }

export class Occupancy {
  #bins = new Map<number, Bin>()
  #last = 0
  readonly #tau: number

  /** What was heard `memoryMs` ago counts about a third of what is heard now. */
  constructor(memoryMs = 10 * 60_000) {
    this.#tau = memoryMs
  }

  /** One line in decibels, spread evenly over `lowHz` to `highHz`. */
  add(row: ArrayLike<number>, lowHz: number, highHz: number, now: number): void {
    const width = (highHz - lowHz) / row.length
    if (!row.length || !(width > 0) || now <= this.#last) return
    const lasted = Math.min(GAP_MS, this.#last ? now - this.#last : 100)
    this.#last = now
    const known = Array.from(row).filter(Number.isFinite).sort((a, b) => a - b)
    if (!known.length) return
    // A third of a busy band is still noise.
    const level = known[Math.floor(known.length / 3)]! + OVER_DB
    const first = Math.ceil(lowHz / BIN_HZ)
    const last = Math.floor(highHz / BIN_HZ) - 1
    for (let bin = first; bin <= last; bin++) {
      const from = Math.max(0, Math.floor((bin * BIN_HZ - lowHz) / width))
      const to = Math.min(row.length, Math.max(from + 1, Math.ceil(((bin + 1) * BIN_HZ - lowHz) / width)))
      let busy = false
      for (let i = from; i < to && !busy; i++) busy = row[i]! > level
      const b = this.#bins.get(bin) ?? { at: now, seen: 0, busy: 0 }
      const keep = Math.exp(-(now - b.at) / this.#tau)
      b.seen = b.seen * keep + lasted
      b.busy = b.busy * keep + (busy ? lasted : 0)
      b.at = now
      this.#bins.set(bin, b)
    }
  }

  /** The share of the time with a signal, 0 to 1, or null where too little was heard. */
  share(hz: number, leastMs = 10_000): number | null {
    const b = this.#bins.get(Math.floor(hz / BIN_HZ))
    return b && b.seen >= leastMs ? b.busy / b.seen : null
  }

  /** `columns` values from `lowHz` to `highHz`, the busiest in each. */
  shares(lowHz: number, highHz: number, columns: number, leastMs?: number): (number | null)[] {
    const step = (highHz - lowHz) / columns
    return Array.from({ length: columns }, (_, i) => {
      let most: number | null = null
      for (let hz = lowHz + i * step; hz < lowHz + (i + 1) * step; hz += Math.min(BIN_HZ, step)) {
        const share = this.share(hz, leastMs)
        if (share !== null && (most === null || share > most)) most = share
      }
      return most
    })
  }

  /**
   * Stretches of at least `widthHz` with no signal for a minute or longer, the
   * nearest to `nearHz` first. `taken` are frequencies that others reported in
   * use, which this receiver may not hear. A frequency can be in use all the
   * same, so the operator still has to listen and ask.
   */
  clear(lowHz: number, highHz: number, widthHz: number, nearHz: number, taken: number[] = []): Clear[] {
    const found: Clear[] = []
    let from: number | null = null
    const end = Math.floor(highHz / BIN_HZ)
    for (let bin = Math.ceil(lowHz / BIN_HZ); bin <= end; bin++) {
      const hz = bin * BIN_HZ
      const share = bin < end ? this.share(hz, 60_000) : null
      const free = share !== null && share < 0.02 && !taken.some((t) => Math.abs(t - (hz + BIN_HZ / 2)) < widthHz / 2)
      if (free) from ??= hz
      else if (from !== null) {
        if (hz - from >= widthHz) found.push({ fromHz: from, toHz: hz })
        from = null
      }
    }
    const away = (c: Clear) => (nearHz < c.fromHz ? c.fromHz - nearHz : nearHz > c.toHz ? nearHz - c.toHz : 0)
    return found.sort((a, b) => away(a) - away(b))
  }

  /** Where to go in a clear stretch: the place nearest `nearHz` with room on both sides. */
  static place(c: Clear, widthHz: number, nearHz: number): number {
    const [low, high] = [c.fromHz + widthHz / 2, c.toHz - widthHz / 2]
    return Math.min(Math.max(nearHz, low), high)
  }

  forget(): void {
    this.#bins.clear()
    this.#last = 0
  }
}
