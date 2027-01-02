/// <reference lib="webworker" />
import { initSync, MadeUp, Wave, Workspace } from "./pkg/fathomsdr_web.js"
import type { Heard, Receiver, WaveInfo } from "./recording.ts"

// One thread of the engine. It reads the recording itself, so samples never
// pass through the page. `Engine` in engine.ts decides who does what.

/** Audio rate of the page. */
const RATE = 48000

let workspace: Workspace
/** The file of a recording, or where to get the samples of a live receiver. */
let data: Blob | string
let sampleBytes = 1
let made: MadeUp | null = null
/** What the samples need when the file is a WAV file. */
let wave: { file: Wave; info: WaveInfo } | null = null

function openWave(file: Blob, name: string) {
  const reader = new FileReaderSync()
  const opened = new Wave({ size: file.size, read: (from: number, to: number) => new Uint8Array(reader.readAsArrayBuffer(file.slice(from, to))) }, name)
  return { file: opened, info: JSON.parse(opened.info()) as WaveInfo }
}

async function read(from: number, to: number) {
  if (wave && typeof data !== "string") {
    const { dataStart, sampleBytes } = wave.info
    return wave.file.convert(new Uint8Array(await data.slice(dataStart + from * sampleBytes, dataStart + to * sampleBytes).arrayBuffer()))
  }
  if (typeof data !== "string") return new Uint8Array(await data.slice(from * sampleBytes, to * sampleBytes).arrayBuffer())
  const answer = await fetch(`${data}&from=${from}&to=${to}`)
  if (!answer.ok) throw Error("This part is no longer kept.")
  return new Uint8Array(await answer.arrayBuffer())
}

const calls = {
  start(module: WebAssembly.Module) {
    initSync({ module })
  },
  /** The recording's `Info`, as JSON. */
  open(meta: string, file: Blob | string): string {
    workspace = new Workspace(meta)
    data = file
    const info = workspace.info()
    sampleBytes = (JSON.parse(info) as { sampleBytes: number }).sampleBytes
    return info
  },
  /** What the header of a WAV file says. */
  wave(file: Blob, name: string): WaveInfo {
    return openWave(file, name).info
  },
  /** Open a WAV file that was recorded around `centerHz`. */
  openWave(file: Blob, name: string, centerHz: number): string {
    const opened = openWave(file, name)
    const info = calls.open(opened.file.meta(centerHz), file)
    wave = opened
    return info
  },
  /** More of a live receiver, with its `Info` as JSON. */
  follow(meta: string): string {
    workspace.follow(meta)
    return workspace.info()
  },
  tunings(band: string) {
    return [...workspace.tunings(band)]
  },
  async line(from: number, to: number, size: number, low: number, high: number, columns: number) {
    return workspace.line(await read(from, to), size, low, high, columns)
  },
  async clipped(from: number, to: number) {
    return workspace.clipped(await read(from, to))
  },
  set(r: Receiver, centerHz: number) {
    if (r.mode === "wfm") workspace.set_broadcast(r.id, r.dialHz, r.us75, r.mono, centerHz)
    else if (r.mode === "ams") workspace.set_am_stereo(r.id, r.dialHz, r.widthHz, r.mono, centerHz)
    else workspace.set_receiver(r.id, r.dialHz, r.widthHz, r.mode, r.squelch, r.blanker, r.reduceDb, centerHz)
  },
  remove(id: number) {
    workspace.remove_receiver(id)
  },
  restart() {
    workspace.restart()
  },
  /** Run this thread's receivers over a part of the recording. */
  async listen(from: number, to: number, ids: readonly number[]) {
    const events = JSON.parse(workspace.listen(await read(from, to), from)) as Heard[]
    return { events, receivers: ids.map(id => ({ id, audio: workspace.take_audio(id, RATE), stereo: workspace.stereo(id), station: workspace.station(id) })) }
  },
  scanSamples(): number {
    return workspace.scan_samples()
  },
  async scanStart(from: number, to: number, centerHz: number, band: string) {
    return workspace.scan_start(await read(from, to), centerHz, band)
  },
  scanStep(): string {
    return workspace.scan_step()
  },
  make(kind: string) {
    made = new MadeUp(kind)
  },
  /** Add a tenth of a second. */
  grow() {
    made?.grow(Math.round(made.rate() / 10))
  },
  finish() {
    if (!made) throw Error("Nothing was started.")
    const [meta, signals] = [made.meta(), made.signals()]
    const file = new Blob([made.data() as Uint8Array<ArrayBuffer>])
    made = null
    return { meta, signals, file }
  },
}
export type Calls = typeof calls
export type Ask = { id: number; name: keyof Calls; args: unknown[] }
export type Answer = { id: number; value?: unknown; error?: string }

// One at a time and in order, also when one waits for the file.
let last: Promise<void> = Promise.resolve()
self.onmessage = ({ data: { id, name, args } }: MessageEvent<Ask>) => {
  last = last.then(async () => {
    try {
      const value = await (calls[name] as (...args: unknown[]) => unknown)(...args)
      self.postMessage({ id, value } satisfies Answer)
    } catch (e) {
      self.postMessage({ id, error: e instanceof Error ? e.message : String(e) } satisfies Answer)
    }
  })
}
