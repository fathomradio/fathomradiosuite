import type { Answer, Ask, Calls } from "./engine.worker.ts"
import type { Heard, Info, Receiver, WaveInfo } from "./recording.ts"

/** The part of a `Worker` that is used here, so that tests can stand in for it. */
export interface Thread {
  onmessage: ((event: MessageEvent<Answer>) => void) | null
  onerror: ((event: ErrorEvent) => void) | null
  postMessage(ask: Ask): void
  terminate(): void
}
export interface Piece { events: Heard[]; receivers: { id: number; audio: Float32Array; stereo: number; station: string }[] }

type Result<K extends keyof Calls> = Awaited<ReturnType<Calls[K]>>

/** Threads to use: leave a core for the page. There is no use for more than there are receivers. */
export const threads = (cores: number, most: number) => Math.min(most, Math.max(1, cores - 1))

/** Asks one worker, and waits for its answers. */
class Hand {
  private waiting = new Map<number, { done: (value: never) => void; failed: (e: Error) => void }>()
  private asked = 0
  private thread: Thread
  constructor(thread: Thread) {
    this.thread = thread
    thread.onmessage = ({ data }) => {
      const one = this.waiting.get(data.id)
      this.waiting.delete(data.id)
      if (data.error === undefined) one?.done(data.value as never)
      else one?.failed(Error(data.error))
    }
    thread.onerror = event => {
      for (const one of this.waiting.values()) one.failed(Error(event.message || "A part of the receiver stopped."))
      this.waiting.clear()
    }
  }

  ask<K extends keyof Calls>(name: K, ...args: Parameters<Calls[K]>): Promise<Result<K>> {
    const id = (this.asked += 1)
    return new Promise((done, failed) => {
      this.waiting.set(id, { done, failed })
      this.thread.postMessage({ id, name, args })
    })
  }

  end() {
    this.thread.terminate()
  }
}

/**
 * The receivers and the waterfall of one recording, on threads of their own.
 * Each receiver stays on one thread. Waterfall lines go to whichever is free.
 */
export class Engine {
  private hands: Hand[]
  private homes = new Map<number, Hand>()

  constructor(module: WebAssembly.Module, count: number, spawn: () => Thread) {
    this.hands = Array.from({ length: count }, () => new Hand(spawn()))
    // What fails here also fails in `open` or `make`, which say so.
    for (const hand of this.hands) hand.ask("start", module).catch(() => {})
  }

  async open(meta: string, data: Blob | string): Promise<Info> {
    const all = await Promise.all(this.hands.map(hand => hand.ask("open", meta, data)))
    return JSON.parse(all[0]!) as Info
  }

  /** What the header of a WAV file says. */
  wave(file: Blob, name: string): Promise<WaveInfo> { return this.hands[0]!.ask("wave", file, name) }

  /** Open a WAV file that was recorded around `centerHz`. */
  async openWave(file: Blob, name: string, centerHz: number): Promise<Info> {
    const all = await Promise.all(this.hands.map(hand => hand.ask("openWave", file, name, centerHz)))
    return JSON.parse(all[0]!) as Info
  }

  /** Take what a live receiver gave since. The receivers stay as they are. */
  async follow(meta: string): Promise<Info> {
    const all = await Promise.all(this.hands.map(hand => hand.ask("follow", meta)))
    return JSON.parse(all[0]!) as Info
  }

  /** Make a recording. `progress` gets 0 to 100. */
  async make(kind: string, seconds: number, progress: (percent: number) => void) {
    const hand = this.hands[0]!
    await hand.ask("make", kind)
    for (let n = 0; n < 10 * seconds; n += 1) {
      progress(Math.round((10 * n) / seconds))
      await hand.ask("grow")
    }
    return hand.ask("finish")
  }

  /** Do `jobs` on every thread at once, each taking the next one when it is free. Stops when `on` says false. */
  private async share<T>(jobs: readonly T[], on: () => boolean, work: (hand: Hand, job: T) => Promise<void>) {
    let next = 0
    await Promise.all(this.hands.map(async hand => {
      while (next < jobs.length && on()) await work(hand, jobs[next++]!)
    }))
  }

  /** Waterfall lines, in the order given as near as threads allow. */
  lines(jobs: readonly { line: number; from: number; to: number }[], size: number, low: number, high: number, columns: number, on: () => boolean, got: (line: number, levels: Float32Array) => void) {
    return this.share(jobs, on, async (hand, job) => {
      const levels = await hand.ask("line", job.from, job.to, size, low, high, columns)
      if (on()) got(job.line, levels)
    })
  }

  /** How many samples are at full scale in each part. */
  async clipped(parts: readonly (readonly [number, number])[], on: () => boolean): Promise<number[]> {
    const counts = parts.map(() => 0)
    await this.share(parts.map((part, n) => ({ part, n })), on, async (hand, { part, n }) => { counts[n] = await hand.ask("clipped", ...part) })
    return counts
  }

  /** Add or change a receiver. When it is refused, the one there was goes on. */
  async set(r: Receiver, centerHz: number) {
    const old = this.homes.get(r.id)
    const busy = (hand: Hand) => [...this.homes.values()].filter(h => h === hand).length
    const hand = old ?? this.hands.reduce((a, b) => (busy(b) < busy(a) ? b : a))
    this.homes.set(r.id, hand)
    try {
      await hand.ask("set", r, centerHz)
    } catch (e) {
      if (!old) this.homes.delete(r.id)
      throw e
    }
  }

  remove(id: number) {
    void this.homes.get(id)?.ask("remove", id)
    this.homes.delete(id)
  }

  /** Start every receiver afresh, before playing from another place. */
  restart() {
    for (const hand of new Set(this.homes.values())) void hand.ask("restart")
  }

  /** Run every receiver over a part of the recording, all at the same time. */
  async listen(from: number, to: number): Promise<Piece> {
    const parts = await Promise.all([...new Set(this.homes.values())].map(hand =>
      hand.ask("listen", from, to, [...this.homes].filter(([, home]) => home === hand).map(([id]) => id))))
    return {
      events: parts.flatMap(p => p.events).sort((a, b) => a.sample - b.sample),
      receivers: parts.flatMap(p => p.receivers),
    }
  }

  // A search keeps its place on one thread: the one that gets receivers last.
  private get searcher() { return this.hands.at(-1)! }
  scanSamples() { return this.searcher.ask("scanSamples") }
  scanStart(from: number, to: number, centerHz: number, band: string) { return this.searcher.ask("scanStart", from, to, centerHz, band) }
  /** Where a live receiver has to go to search a whole band. */
  tunings(band: string) { return this.searcher.ask("tunings", band) }
  scanStep() { return this.searcher.ask("scanStep") }

  /** End the threads. Nothing that was asked is answered any more. */
  close() {
    for (const hand of this.hands) hand.end()
  }
}
