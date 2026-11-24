import init, { SpotQuality, analyze_iq_pcm, analyze_pcm, prepare_offline } from "./pkg/fathom_wasm.js"
import wasmUrl from "./pkg/fathom_wasm_bg.wasm?url"
import type { Analysis, Channel, Spectrogram, Spot } from "./types"

const CHUNK_SECONDS = 90
const OVERLAP_SECONDS = 4
const MAX_COLUMNS = 900

type TuneJob = {
  pitchHz: number
  sideband: string
  dialReference: string
  copies: number
  masterCopies: number
  masterText: string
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

type CancelJob = { kind: "cancel" }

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
let ready: Promise<void> | undefined

function boot() {
  ready ??= init(wasmUrl).then(() => undefined)
  return ready
}

function post(message: object) {
  self.postMessage(message)
}

self.onmessage = (event: MessageEvent<PcmJob | FileJob | CancelJob>) => {
  const msg = event.data
  if (msg.kind === "cancel") {
    active = 0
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

async function copyPcm(msg: PcmJob) {
  await copySamples(msg, msg.samples, msg.sampleRate, false)
}

async function copyFile(msg: FileJob) {
  post(progress(msg.id, 0, 0, 0, null))
  const prepared = prepare_offline(msg.bytes, msg.hint, msg.sampleRate)
  const sampleRate = prepared.sample_rate
  const iq = prepared.iq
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
  const stepFrames = Math.max(1, Math.round((CHUNK_SECONDS - OVERLAP_SECONDS) * sampleRate))
  let columns: ColumnBuf | null = null
  let channels: Channel[] = []
  let spots: Spot[] = []
  let dialKhz = dial
  const quality = new SpotQuality(msg.masterText, msg.copies, msg.masterCopies, 600, 0.2)

  post(progress(id, 0, totalSeconds, 0, null))
  for (let frame = 0; frame < frames; ) {
    if (active !== id) return
    const end = Math.min(frames, frame + chunkFrames)
    const slice = samples.subarray(frame * stride, end * stride)
    const json = iq
      ? analyze_iq_pcm(slice, sampleRate, dial, 1, msg.pitchHz, msg.sideband, msg.dialReference)
      : analyze_pcm(slice, sampleRate, dial, 1, msg.pitchHz, msg.sideband, msg.dialReference)
    const analysis = JSON.parse(json) as Analysis
    dialKhz = analysis.dialKhz || dialKhz
    const duration = (end - frame) / sampleRate
    const first = frame === 0
    const last = end === frames
    const keepFrom = first ? 0 : OVERLAP_SECONDS / 2
    const keepTo = last ? duration + 1 : duration - OVERLAP_SECONDS / 2
    const spoken = analysis.channels.map((channel) => ({
      ...channel,
      text: textBetween(channel, keepFrom, keepTo),
    }))
    const spec = first ? analysis.spectrogram : dropLeading(analysis.spectrogram, OVERLAP_SECONDS, sampleRate)
    columns = appendColumns(columns, spec)
    channels = mergeChannels(channels, spoken)
    spots = JSON.parse(quality.assess(JSON.stringify(analysis.spots), end / sampleRate)) as Spot[]
    const shown = view(columns, dialKhz, sampleRate, channels, spots)
    post(progress(id, end / sampleRate, totalSeconds, channels.length, shown))
    await yieldThread()
    if (last) break
    const next = frame + stepFrames
    if (next <= frame) break
    frame = next
  }

  if (active !== id) return
  const analysis = view(columns, dialKhz, sampleRate, channels, spots)
  if (!analysis) {
    post({ kind: "error", id, message: "The recording produced no audio." })
    return
  }
  post({ kind: "done", id, analysis })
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

function textBetween(channel: Channel, fromSec: number, toSec: number): string {
  const chars = channel.chars
  if (!chars || chars.length === 0) return channel.text
  let text = ""
  for (const timed of chars) {
    if (timed.timeSec >= fromSec && timed.timeSec < toSec) text += timed.ch
  }
  return text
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

function mergeChannels(current: Channel[], incoming: Channel[]): Channel[] {
  const next = current.map((channel) => ({ ...channel, callsigns: [...channel.callsigns] }))
  for (const channel of incoming) {
    const text = channel.text.trim()
    if (!text) continue
    const match = next.find((item) => Math.abs(item.frequencyHz - channel.frequencyHz) < 80)
    if (!match) {
      next.push({ ...channel, text, callsigns: [...channel.callsigns] })
      continue
    }
    if (!match.text.endsWith(text)) {
      const gap = match.text && text && !match.text.endsWith(" ") && !text.startsWith(" ") ? " " : ""
      match.text = `${match.text}${gap}${text}`.replace(/[ \t]{2,}/g, " ")
    }
    match.wpm = channel.wpm || match.wpm
    match.snrDb = Math.max(match.snrDb, channel.snrDb)
    match.callsigns = [...new Set([...match.callsigns, ...channel.callsigns])]
  }
  return next.map((channel, index) => ({ ...channel, id: index + 1 }))
}

function yieldThread() {
  return new Promise<void>((resolve) => {
    setTimeout(resolve, 0)
  })
}
