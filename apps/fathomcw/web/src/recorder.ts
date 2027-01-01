// Record the live input to a WAV, so a pileup or a weak opening can be played
// back through Offline later. Receiver audio is mono; I/Q is stereo (left I,
// right Q), which SDR programs and Fathom's Offline mode read as I/Q.

/** Stop on our own before the browser runs out of memory. */
export const RECORD_LIMIT_BYTES = 400 * 1024 * 1024
/** 24-bit keeps a weak signal's detail under a strong one (16-bit is 96 dB). */
export const RECORD_BITS = 24

/** What a recording says about itself, in a LIST/INFO chunk. */
export type RecordingTags = {
  /** The operator's call. */
  call?: string
  /** Where it was recorded: a grid square or a place. */
  qth?: string
  /** Dial (receiver audio) or center (I/Q), kHz. */
  qrgKhz?: number
  /** "I/Q" for left-I right-Q stereo, "audio" for receiver audio. */
  chan: "I/Q" | "audio"
  startedAt: Date
}

export function toInt16(samples: Float32Array): Int16Array {
  const out = new Int16Array(samples.length)
  for (let n = 0; n < samples.length; n += 1) {
    const v = Math.max(-1, Math.min(1, samples[n]))
    out[n] = Math.round(v * 32767)
  }
  return out
}

/** Little-endian 24-bit PCM, three bytes a sample. */
export function toInt24(samples: Float32Array): Uint8Array {
  const out = new Uint8Array(samples.length * 3)
  for (let n = 0; n < samples.length; n += 1) {
    const v = Math.max(-1, Math.min(1, samples[n]))
    const i = Math.round(v * 8388607)
    out[n * 3] = i & 0xff
    out[n * 3 + 1] = (i >> 8) & 0xff
    out[n * 3 + 2] = (i >> 16) & 0xff
  }
  return out
}

const ascii = (value: string) => Array.from(value, (ch) => ch.charCodeAt(0) & 0x7f)

/**
 * A LIST/INFO chunk: ISFT and ICRD, which any tag reader shows, then CALL,
 * QTH, QRG and CHAN, which players skip and Fathom reads back.
 */
export function infoChunk(tags: RecordingTags): Uint8Array {
  const fields: [string, string][] = [
    ["ISFT", "Fathom"],
    ["ICRD", tags.startedAt.toISOString().replace(/\.\d+Z$/, "Z")],
  ]
  if (tags.call?.trim()) fields.push(["CALL", tags.call.trim().toUpperCase()])
  if (tags.qth?.trim()) fields.push(["QTH ", tags.qth.trim()])
  if (tags.qrgKhz !== undefined && Number.isFinite(tags.qrgKhz) && tags.qrgKhz > 0) fields.push(["QRG ", tags.qrgKhz.toFixed(3)])
  fields.push(["CHAN", tags.chan])
  const body: number[] = [...ascii("INFO")]
  for (const [id, value] of fields) {
    const text = [...ascii(value), 0]
    const size = text.length
    body.push(...ascii(id), size & 0xff, (size >> 8) & 0xff, (size >> 16) & 0xff, size >>> 24, ...text)
    if (size & 1) body.push(0)
  }
  const out = new Uint8Array(8 + body.length)
  out.set(ascii("LIST"), 0)
  new DataView(out.buffer).setUint32(4, body.length, true)
  out.set(body, 8)
  return out
}

/** PCM header for `dataBytes` of `bits`-bit samples, with `extra` chunks before the data. */
export function wavHeader(
  sampleRate: number,
  channels: number,
  dataBytes: number,
  bits = 16,
  extra: Uint8Array = new Uint8Array(0),
): Uint8Array {
  const bytes = bits / 8
  const header = new Uint8Array(44 + extra.length)
  const view = new DataView(header.buffer)
  const text = (offset: number, value: string) => header.set(ascii(value), offset)
  text(0, "RIFF")
  view.setUint32(4, 36 + extra.length + dataBytes, true)
  text(8, "WAVE")
  text(12, "fmt ")
  view.setUint32(16, 16, true)
  view.setUint16(20, 1, true)
  view.setUint16(22, channels, true)
  view.setUint32(24, sampleRate, true)
  view.setUint32(28, sampleRate * channels * bytes, true)
  view.setUint16(32, channels * bytes, true)
  view.setUint16(34, bits, true)
  header.set(extra, 36)
  text(36 + extra.length, "data")
  view.setUint32(40 + extra.length, dataBytes, true)
  return header
}

/** What the head of a WAV says: format, length, and Fathom's tags. */
export type WavInfo = {
  sampleRate: number
  channels: number
  bits: number
  seconds: number
  tags: Record<string, string>
}

/**
 * Read the fmt and LIST/INFO chunks from the start of a WAV (the first
 * 64 kB is plenty when the tags come before the data, as ours do). Null when
 * it is not a WAV.
 */
export function readWavInfo(bytes: Uint8Array, fileBytes = bytes.length): WavInfo | null {
  if (bytes.length < 12) return null
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  const id = (at: number) => String.fromCharCode(bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3])
  if (id(0) !== "RIFF" || id(8) !== "WAVE") return null
  let sampleRate = 0
  let channels = 0
  let bits = 0
  let dataBytes = 0
  const tags: Record<string, string> = {}
  let pos = 12
  while (pos + 8 <= bytes.length) {
    const chunk = id(pos)
    const size = view.getUint32(pos + 4, true)
    const start = pos + 8
    if (chunk === "fmt " && start + 16 <= bytes.length) {
      channels = view.getUint16(start + 2, true)
      sampleRate = view.getUint32(start + 4, true)
      bits = view.getUint16(start + 14, true)
    } else if (chunk === "LIST" && start + 4 <= bytes.length && id(start) === "INFO") {
      let at = start + 4
      const end = Math.min(start + size, bytes.length)
      while (at + 8 <= end) {
        const key = id(at).trim()
        const len = view.getUint32(at + 4, true)
        const raw = bytes.subarray(at + 8, Math.min(at + 8 + len, end))
        let value = ""
        for (const b of raw) {
          if (b === 0) break
          value += String.fromCharCode(b)
        }
        tags[key] = value.trim()
        at += 8 + len + (len & 1)
      }
    } else if (chunk === "data") {
      // The data chunk may run past what was read, or past the end of a
      // file that was cut short.
      dataBytes = Math.min(size, Math.max(0, fileBytes - start))
      break
    }
    pos = start + size + (size & 1)
  }
  if (!sampleRate || !channels || !bits) return null
  const frame = channels * (bits / 8)
  return { sampleRate, channels, bits, seconds: dataBytes / frame / sampleRate, tags }
}

/** The dial a tagged recording was made on, kHz, or null. */
export function dialFromTags(info: WavInfo | null): number | null {
  const qrg = Number(info?.tags.QRG)
  return Number.isFinite(qrg) && qrg > 0 ? qrg : null
}

/** A tagged recording that says it holds I/Q, whatever its file is called. */
export function isIqTagged(info: WavInfo | null): boolean {
  return info?.tags.CHAN === "I/Q"
}

/**
 * `fathom-20261206-0612Z-7025.000kHz.wav`, or `...-iq.wav` for I/Q. Offline
 * reads the dial and the I/Q layout back from the name.
 */
export function recordingName(at: Date, dialKhz: number, iq: boolean): string {
  const pad = (value: number) => String(value).padStart(2, "0")
  const day = `${at.getUTCFullYear()}${pad(at.getUTCMonth() + 1)}${pad(at.getUTCDate())}`
  const time = `${pad(at.getUTCHours())}${pad(at.getUTCMinutes())}`
  const dial = Number.isFinite(dialKhz) && dialKhz > 0 ? `-${dialKhz.toFixed(3)}kHz` : ""
  return `fathom-${day}-${time}Z${dial}${iq ? "-iq" : ""}.wav`
}

/**
 * The dial or center in a recording's name, in kHz: Fathom's `7025.000kHz`,
 * or the `_7025kHz_` and `_7025000Hz_` forms common in SDR recordings. Null
 * when there is none.
 */
export function dialFromName(name: string): number | null {
  const khz = /(?:^|[^0-9.])(\d{3,6}(?:\.\d+)?)\s*khz/i.exec(name)
  if (khz) return Number(khz[1])
  const hz = /(?:^|[^0-9.])(\d{6,11})\s*hz/i.exec(name)
  if (hz) return Number(hz[1]) / 1000
  return null
}

/** A stereo WAV that holds I/Q: `-iq.wav`, `_RF.wav`, `_IQ.wav` or `baseband` in the name. */
export function isIqWavName(name: string): boolean {
  const lower = name.toLowerCase()
  if (!lower.endsWith(".wav")) return false
  return /[-_](iq|rf)\.wav$/.test(lower) || lower.includes("baseband")
}

export class Recorder {
  readonly sampleRate: number
  readonly channels: number
  readonly startedAt: Date
  readonly bits: number
  private chunks: Uint8Array[] = []
  private bytes = 0
  full = false

  constructor(sampleRate: number, channels: number, startedAt = new Date(), bits = RECORD_BITS) {
    this.sampleRate = sampleRate
    this.channels = channels
    this.startedAt = startedAt
    this.bits = bits
  }

  /** Samples as the worklet posts them (interleaved for I/Q). False once full. */
  push(samples: Float32Array): boolean {
    if (this.full) return false
    const width = this.bits / 8
    if (this.bytes + samples.length * width > RECORD_LIMIT_BYTES) {
      this.full = true
      return false
    }
    const packed = this.bits === 24 ? toInt24(samples) : new Uint8Array(toInt16(samples).buffer)
    this.chunks.push(packed)
    this.bytes += packed.length
    return true
  }

  get seconds(): number {
    return this.bytes / (this.bits / 8) / this.channels / this.sampleRate
  }

  toBlob(tags?: Omit<RecordingTags, "chan" | "startedAt">): Blob {
    const info = infoChunk({ ...tags, chan: this.channels === 2 ? "I/Q" : "audio", startedAt: this.startedAt })
    const parts: BlobPart[] = [wavHeader(this.sampleRate, this.channels, this.bytes, this.bits, info) as BlobPart]
    for (const chunk of this.chunks) parts.push(chunk as BlobPart)
    return new Blob(parts, { type: "audio/wav" })
  }
}

export function formatClock(seconds: number): string {
  const whole = Math.floor(seconds)
  const minutes = Math.floor(whole / 60)
  return `${minutes}:${String(whole % 60).padStart(2, "0")}`
}
