// How much of the time each frequency has a signal, from the lines of a
// waterfall, and where it is clear. It goes by RF, so tuning does not spoil it.

const BIN_HZ = 25
/** Below this share of the time it was a click or a peak of the noise. */
export const IN_USE = 0.02
/** Decibels over the noise that count as a signal. */
const OVER_DB = 6
/** What is this far under the noise lies outside of the receiver's filter, so nothing is known there. */
const DEAF_DB = 12
/** Lines are taken together, because a single one has peaks of noise as high as a signal. */
const LEAST_MS = 400
const LEAST_LINES = 5
/** Lines after a longer gap stand for this long only. */
const GAP_MS = 2_000
/** About 2.5 MHz. Tuning over more forgets everything, so that the memory stays small. */
const MOST_BINS = 100_000

type Bin = { at: number; seen: number; busy: number }

export type Clear = { fromHz: number; toHz: number }

export class Occupancy {
  #bins = new Map<number, Bin>()
  #last = 0
  /** The loudest of each bin since the last count. */
  #loud = new Float32Array(0)
  #first = 0
  #lines = 0
  #since = 0
  readonly #tau: number

  /** What was heard `memoryMs` ago counts about a third of what is heard now. */
  constructor(memoryMs = 10 * 60_000) {
    this.#tau = memoryMs
  }

  /** One line in decibels, spread evenly over `lowHz` to `highHz`. */
  add(row: ArrayLike<number>, lowHz: number, highHz: number, now: number): void {
    const width = (highHz - lowHz) / row.length
    if (!row.length || !(width > 0) || now < this.#last) return
    const first = Math.ceil(lowHz / BIN_HZ)
    const count = Math.floor(highHz / BIN_HZ) - first
    if (count <= 0) return
    // The lines of another part of the band, or of before a retune, do not mix.
    if (!this.#lines || first !== this.#first || count !== this.#loud.length) {
      this.#loud = new Float32Array(count).fill(-Infinity)
      this.#first = first
      this.#lines = 0
      this.#since = now
    }
    for (let bin = 0; bin < count; bin++) {
      const hz = (first + bin) * BIN_HZ - lowHz
      const from = Math.max(0, Math.floor(hz / width))
      const to = Math.min(row.length, Math.max(from + 1, Math.ceil((hz + BIN_HZ) / width)))
      let most = this.#loud[bin]!
      for (let i = from; i < to; i++) if (row[i]! > most) most = row[i]!
      this.#loud[bin] = most
    }
    this.#lines++
    if (this.#lines >= LEAST_LINES && now - this.#since >= LEAST_MS) this.#count(now)
  }

  #count(now: number): void {
    const lasted = Math.min(GAP_MS, now - (this.#last || this.#since))
    this.#last = now
    this.#lines = 0
    const known = this.#loud.filter(Number.isFinite).sort()
    if (!known.length) return
    if (this.#bins.size > MOST_BINS) this.#bins.clear()
    // A third of a busy band is still noise.
    const noise = known[Math.floor(known.length / 3)]!
    // Half of the band at once is no traffic: the input just started, a static
    // crash, or the radio's own transmission.
    if (known[Math.floor(known.length / 2)]! > noise + OVER_DB) return
    for (let i = 0; i < this.#loud.length; i++) {
      if (!(this.#loud[i]! > noise - DEAF_DB)) continue
      const bin = this.#first + i
      const b = this.#bins.get(bin) ?? { at: now, seen: 0, busy: 0 }
      const keep = Math.exp(-(now - b.at) / this.#tau)
      b.seen = b.seen * keep + lasted
      b.busy = b.busy * keep + (this.#loud[i]! > noise + OVER_DB ? lasted : 0)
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
      const free = share !== null && share < IN_USE && !taken.some((t) => Math.abs(t - (hz + BIN_HZ / 2)) < widthHz / 2)
      if (free) from ??= hz
      else if (from !== null) {
        if (hz - from >= widthHz) found.push({ fromHz: from, toHz: hz })
        from = null
      }
    }
    const away = (c: Clear) => (nearHz < c.fromHz ? c.fromHz - nearHz : nearHz > c.toHz ? nearHz - c.toHz : 0)
    return found.sort((a, b) => away(a) - away(b))
  }

  /** The nearest clear place, or null while none is known. */
  clearNear(lowHz: number, highHz: number, widthHz: number, nearHz: number, taken: number[] = []): number | null {
    const best = this.clear(lowHz, highHz, widthHz, nearHz, taken)[0]
    return best ? Occupancy.place(best, widthHz, nearHz) : null
  }

  /** Where to go in a clear stretch: the place nearest `nearHz` with room on both sides. */
  static place(c: Clear, widthHz: number, nearHz: number): number {
    const [low, high] = [c.fromHz + widthHz / 2, c.toHz - widthHz / 2]
    return Math.min(Math.max(nearHz, low), high)
  }

  forget(): void {
    this.#bins.clear()
    this.#last = 0
    this.#lines = 0
  }
}
