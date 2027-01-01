import init, { SpotQuality, analyze_iq_pcm, analyze_pcm, copy_at_width, keying, prepare_offline } from "./pkg/fathom_wasm.js"
import wasmUrl from "./pkg/fathom_wasm_bg.wasm?url"
import type { Analysis, Channel, Keying, Spectrogram, Spot } from "./types"
import { SliceCopy, sliceStarts } from "./slices.ts"

const CHUNK_SECONDS = 90
const OVERLAP_SECONDS = 12
const MAX_COLUMNS = 900
/** Keying is measured over this much, of this many stations. */
const KEYING_SECONDS = 30
const MOST_KEYING = 40

type TuneJob = {
  pitchHz: number
  sideband: string
  dialReference: string
  copies: number
  masterCopies: number
  masterText: string
  /** 1 is the normal detector; higher opens weaker signals. */
  sensitivity?: number
  /** Correct gain and phase mismatch in an I/Q recording before decoding. */
  iqBalance?: boolean
  /** Also measure how evenly each station is keyed, over the end of the audio. */
  keying?: boolean
  /** Hold the samples here for `filter` jobs, instead of giving them back. */
  hold?: boolean
}

type PcmJob = TuneJob & {
  kind: "pcm"
  id: number
  samples: Float32Array
  sampleRate: number
  dialKhz: number
}

type FileJob = TuneJob & {
  kind: "file"
  id: number
  bytes: Uint8Array
  hint: string
  sampleRate: number
  dialKhz: number
}

/** Copy one signal of the held samples `of` once more, through a filter of this width. */
type FilterJob = { kind: "filter"; id: number; of: number; frequencyHz: number; widthHz: number }

type CancelJob = { kind: "cancel" }

type Held = { samples: Float32Array; sampleRate: number; iq: boolean }

type ColumnBuf = {
  bins: number
  hop: number
  binHz: number
  freqMinHz: number
  sampleRate: number
  count: number
  data: Uint8Array
}

let active = 0
const held = new Map<number, Held>()
let ready: Promise<void> | undefined

function boot() {
  ready ??= init({ module_or_path: wasmUrl }).then(() => undefined)
  return ready
}

function post(message: object, transfer: Transferable[] = []) {
  self.postMessage(message, { transfer })
}

self.onmessage = (event: MessageEvent<PcmJob | FileJob | FilterJob | CancelJob>) => {
  const msg = event.data
  if (msg.kind === "cancel") {
    active = 0
    return
  }
  if (msg.kind === "filter") {
    void copyFiltered(msg)
    return
  }
  active = msg.id
  void run(msg)
}

async function run(msg: PcmJob | FileJob) {
  try {
    await boot()
    if (active !== msg.id) return
    if (msg.kind === "pcm") await copyPcm(msg)
    else await copyFile(msg)
  } catch (err) {
    if (active !== msg.id) return
    const message = err instanceof Error ? err.message : "Could not decode that file."
    post({ kind: "error", id: msg.id, message })
  }
}

async function copyFiltered(msg: FilterJob) {
  try {
    await boot()
    const audio = held.get(msg.of)
    if (!audio) throw new Error("That audio is gone.")
    const { samples, sampleRate, iq } = audio
    const stride = iq ? 2 : 1
    const frames = Math.floor(samples.length / stride)
    const length = Math.max(1, Math.round(CHUNK_SECONDS * sampleRate))
    const copy = new SliceCopy()
    let channel: Channel | null = null
    for (const frame of sliceStarts(frames, length, Math.round(OVERLAP_SECONDS * sampleRate))) {
      const end = Math.min(frames, frame + length)
      const json = copy_at_width(samples.subarray(frame * stride, end * stride), iq, sampleRate, msg.frequencyHz, msg.widthHz)
      channel = copy.add(json ? [JSON.parse(json) as Channel] : [], frame / sampleRate, end / sampleRate)[0] ?? null
      await yieldThread()
    }
    post({ kind: "filtered", id: msg.id, channel })
  } catch (err) {
    post({ kind: "filtered", id: msg.id, channel: null, message: err instanceof Error ? err.message : "Could not decode that." })
  }
}

async function copyPcm(msg: PcmJob) {
  await copySamples(msg, msg.samples, msg.sampleRate, false)
}

async function copyFile(msg: FileJob) {
  post(progress(msg.id, 0, 0, 0, null))
  const prepared = prepare_offline(msg.bytes, msg.hint, msg.sampleRate)
  const sampleRate = prepared.sample_rate
  const iq = prepared.iq
  if (iq && msg.iqBalance) prepared.balance_iq()
  const samples = prepared.samples()
  await copySamples(msg, samples, sampleRate, iq)
}

async function copySamples(msg: PcmJob | FileJob, samples: Float32Array, sampleRate: number, iq: boolean) {
  const id = msg.id
  const dial = msg.dialKhz
  const stride = iq ? 2 : 1
  const frames = Math.floor(samples.length / stride)
  const totalSeconds = frames / Math.max(1, sampleRate)
  const chunkFrames = Math.max(1, Math.round(CHUNK_SECONDS * sampleRate))
  const overlapFrames = Math.round(OVERLAP_SECONDS * sampleRate)
  const copy = new SliceCopy()
  let columns: ColumnBuf | null = null
  let channels: Channel[] = []
  let spots: Spot[] = []
  let dialKhz = dial
  const quality = new SpotQuality(msg.masterText, msg.copies, msg.masterCopies, 600, 0.2)

  post(progress(id, 0, totalSeconds, 0, null))
  let done = 0
  for (const frame of sliceStarts(frames, chunkFrames, overlapFrames)) {
    if (active !== id) return
    const end = Math.min(frames, frame + chunkFrames)
    const slice = samples.subarray(frame * stride, end * stride)
    const json = iq
      ? analyze_iq_pcm(slice, sampleRate, dial, msg.sensitivity ?? 1, msg.pitchHz, msg.sideband, msg.dialReference)
      : analyze_pcm(slice, sampleRate, dial, msg.sensitivity ?? 1, msg.pitchHz, msg.sideband, msg.dialReference)
    const analysis = JSON.parse(json) as Analysis
    dialKhz = analysis.dialKhz || dialKhz
    const shared = (done - frame) / sampleRate
    const spec = shared > 0 ? dropLeading(analysis.spectrogram, shared, sampleRate) : analysis.spectrogram
    columns = appendColumns(columns, spec)
    channels = copy.add(analysis.channels, frame / sampleRate, end / sampleRate)
    spots = JSON.parse(quality.assess(JSON.stringify(copy.fresh(analysis.spots)), end / sampleRate)) as Spot[]
    const shown = view(columns, dialKhz, sampleRate, channels, spots)
    post(progress(id, end / sampleRate, totalSeconds, channels.length, shown))
    done = end
    await yieldThread()
  }

  if (msg.keying) {
    const end = samples.subarray(Math.max(0, frames - Math.round(KEYING_SECONDS * sampleRate)) * stride)
    for (const channel of channels.slice(0, MOST_KEYING)) {
      if (active !== id) return
      const found = keying(end, iq, sampleRate, channel.frequencyHz, channel.wpm)
      channel.keying = found ? (JSON.parse(found) as Keying) : null
      await yieldThread()
    }
  }
  if (active !== id) return
  const analysis = view(columns, dialKhz, sampleRate, channels, spots)
  if (!analysis) {
    post({ kind: "error", id, message: "The recording produced no audio." })
    return
  }
  if (msg.hold) {
    held.set(id, { samples, sampleRate, iq })
    post({ kind: "done", id, analysis })
    return
  }
  // The samples go back for playback; this worker is done with them.
  const audio = { samples, sampleRate, iq }
  post({ kind: "done", id, analysis, audio }, [samples.buffer])
}

function progress(id: number, doneSeconds: number, totalSeconds: number, carriers: number, analysis: Analysis | null) {
  return { kind: "progress" as const, id, doneSeconds, totalSeconds, carriers, analysis }
}

function view(
  columns: ColumnBuf | null,
  dialKhz: number,
  sampleRate: number,
  channels: Channel[] = [],
  spots: Spot[] = [],
): Analysis | null {
  if (!columns || columns.count === 0) return null
  const length = columns.count * columns.bins
  const packed = new Array<number>(length)
  for (let i = 0; i < length; i += 1) packed[i] = columns.data[i]
  const spectrogram: Spectrogram = {
    sampleRate: columns.sampleRate || sampleRate,
    hop: columns.hop,
    bins: columns.bins,
    binHz: columns.binHz,
    freqMinHz: columns.freqMinHz,
    columns: packed,
    columnCount: columns.count,
  }
  return { sampleRate, dialKhz, spectrogram, channels, spots }
}

function appendColumns(buf: ColumnBuf | null, spec: Spectrogram): ColumnBuf | null {
  if (!spec.bins || !spec.columnCount || spec.columns.length < spec.bins * spec.columnCount) return buf
  const bins = spec.bins
  const incoming = spec.columnCount
  let count = (buf?.count ?? 0) + incoming
  let data = new Uint8Array(count * bins)
  if (buf && buf.bins === bins) {
    data.set(buf.data.subarray(0, buf.count * bins))
  } else if (buf && buf.bins !== bins) {
    count = incoming
    data = new Uint8Array(count * bins)
  }
  const base = buf && buf.bins === bins ? buf.count : 0
  for (let column = 0; column < incoming; column += 1) {
    const src = column * bins
    const dst = (base + column) * bins
    for (let bin = 0; bin < bins; bin += 1) data[dst + bin] = spec.columns[src + bin] ?? 0
  }
  let hop = buf && buf.bins === bins ? buf.hop : spec.hop
  while (count > MAX_COLUMNS) {
    const paired = Math.ceil(count / 2)
    const folded = new Uint8Array(paired * bins)
    for (let column = 0; column < paired; column += 1) {
      const left = Math.min(count - 1, column * 2)
      const right = Math.min(count - 1, left + 1)
      for (let bin = 0; bin < bins; bin += 1) {
        folded[column * bins + bin] = Math.max(data[left * bins + bin], data[right * bins + bin])
      }
    }
    data = folded
    count = paired
    hop *= 2
  }
  return {
    bins,
    hop,
    binHz: spec.binHz,
    freqMinHz: spec.freqMinHz,
    sampleRate: spec.sampleRate,
    count,
    data,
  }
}

function dropLeading(spec: Spectrogram, seconds: number, sampleRate: number): Spectrogram {
  if (!spec.hop || spec.hop <= 0 || spec.columnCount <= 1) return spec
  const drop = Math.min(spec.columnCount - 1, Math.round((seconds * sampleRate) / spec.hop))
  if (drop <= 0) return spec
  return {
    ...spec,
    columns: spec.columns.slice(drop * spec.bins),
    columnCount: spec.columnCount - drop,
  }
}

function yieldThread() {
  return new Promise<void>((resolve) => {
    setTimeout(resolve, 0)
  })
}
