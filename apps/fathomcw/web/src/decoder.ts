import init from "./pkg/fathom_wasm.js"
import type { Analysis } from "./types"
import type { Recording } from "./player"
import { isIqTagged, isIqWavName, readWavInfo } from "./recorder"

let ready: Promise<void> | undefined

export function startDecoder(): Promise<void> {
  ready ??= init().then(() => undefined)
  return ready
}

const RAW = new Set(["s16", "s16le", "pcm", "f32", "f32le", "u8", "cf32", "iq", "cfloat", "cs16", "cu8"])

export function isRawName(name: string) {
  const ext = name.split(".").pop()?.toLowerCase() ?? ""
  return RAW.has(ext)
}

export type DecodeUpdate = {
  doneSeconds: number
  totalSeconds: number
  carriers: number
  analysis: Analysis | null
}

export class DecodeCancelled extends Error {
  constructor() {
    super("cancelled")
    this.name = "DecodeCancelled"
  }
}

type WorkerProgress = DecodeUpdate & { kind: "progress"; id: number }
type WorkerDone = { kind: "done"; id: number; analysis: Analysis; audio?: Recording }
type WorkerError = { kind: "error"; id: number; message: string }

type Job = {
  resolve: (analysis: Analysis) => void
  reject: (err: Error) => void
  onProgress?: (update: DecodeUpdate) => void
  onAudio?: (audio: Recording) => void
}

const worker = new Worker(new URL("./decode.worker.ts", import.meta.url), { type: "module" })
const jobs = new Map<number, Job>()
let nextId = 0

worker.onmessage = (event: MessageEvent<WorkerProgress | WorkerDone | WorkerError>) => {
  const msg = event.data
  const job = jobs.get(msg.id)
  if (!job) return
  if (msg.kind === "progress") {
    job.onProgress?.(msg)
    return
  }
  jobs.delete(msg.id)
  if (msg.kind === "error") job.reject(new Error(msg.message))
  else if (!msg.analysis) job.reject(new Error("The recording produced no audio."))
  else {
    if (msg.audio) job.onAudio?.(msg.audio)
    job.resolve(msg.analysis)
  }
}

worker.onerror = () => {
  for (const job of jobs.values()) job.reject(new Error("The decoder stopped."))
  jobs.clear()
}

function cancelOutstanding() {
  if (jobs.size === 0) return
  worker.postMessage({ kind: "cancel" })
  for (const job of jobs.values()) job.reject(new DecodeCancelled())
  jobs.clear()
}

function enqueue(
  message: object,
  transfer: Transferable[],
  onProgress?: (update: DecodeUpdate) => void,
  onAudio?: (audio: Recording) => void,
): Promise<Analysis> {
  cancelOutstanding()
  const id = ++nextId
  return new Promise((resolve, reject) => {
    jobs.set(id, { resolve, reject, onProgress, onAudio })
    worker.postMessage({ ...message, id }, transfer)
  })
}

export type DecodeTune = {
  pitchHz: number
  sideband: string
  dialReference: string
  copies: number
  masterCopies: number
  masterText: string
  /** Correct gain and phase mismatch in an I/Q recording before decoding. */
  iqBalance?: boolean
}

export async function decodeFile(
  file: File,
  sampleRate: number,
  dialKhz: number,
  tune: DecodeTune,
  onProgress?: (update: DecodeUpdate) => void,
  onAudio?: (audio: Recording) => void,
): Promise<Analysis> {
  const buffer = await file.arrayBuffer()
  const ext = file.name.split(".").pop()?.toLowerCase() ?? "auto"
  const bytes = new Uint8Array(buffer)
  // Our recordings say they hold I/Q, so a renamed one still opens as I/Q.
  const iqWav = isIqWavName(file.name) || isIqTagged(readWavInfo(bytes.subarray(0, 65_536), bytes.length))
  const hint = iqWav ? "wav-iq" : isRawName(file.name) ? (ext === "iq" || ext === "cfloat" ? "cf32" : ext) : ext || "auto"
  try {
    const copy = bytes.slice()
    return await enqueue({ kind: "file", bytes: copy, hint, sampleRate, dialKhz, ...tune }, [copy.buffer], onProgress, onAudio)
  } catch (err) {
    if (err instanceof DecodeCancelled || isRawName(file.name) || iqWav) throw err
    const audio = await decodeBuffer(buffer.slice(0))
    const mixed = await mixToMono(audio)
    return enqueue(
      { kind: "pcm", samples: mixed, sampleRate: audio.sampleRate, dialKhz, ...tune },
      [mixed.buffer],
      onProgress,
      onAudio,
    )
  }
}

let audioContext: AudioContext | undefined

function decodeBuffer(buffer: ArrayBuffer) {
  audioContext ??= new AudioContext()
  return audioContext.decodeAudioData(buffer)
}

async function mixToMono(audio: AudioBuffer) {
  const mixed = new Float32Array(audio.length)
  const channels = audio.numberOfChannels
  const data = Array.from({ length: channels }, (_, channel) => audio.getChannelData(channel))
  const step = 250_000
  for (let start = 0; start < mixed.length; start += step) {
    const end = Math.min(mixed.length, start + step)
    for (let i = start; i < end; i += 1) {
      let sum = 0
      for (let channel = 0; channel < channels; channel += 1) sum += data[channel][i]
      mixed[i] = sum / channels
    }
    if (end < mixed.length) await new Promise((resolve) => setTimeout(resolve, 0))
  }
  return mixed
}
