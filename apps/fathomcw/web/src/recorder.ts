// Record the live input to a WAV, so a pileup or a weak opening can be played
// back through Offline later. Receiver audio is mono; I/Q is stereo (left I,
// right Q), which SDR programs and Fathom's Offline mode read as I/Q.

/** Stop on our own before the browser runs out of memory. 16-bit samples. */
export const RECORD_LIMIT_BYTES = 400 * 1024 * 1024

export function toInt16(samples: Float32Array): Int16Array {
  const out = new Int16Array(samples.length)
  for (let n = 0; n < samples.length; n += 1) {
    const v = Math.max(-1, Math.min(1, samples[n]))
    out[n] = Math.round(v * 32767)
  }
  return out
}

/** 44-byte PCM header for `dataBytes` of 16-bit samples. */
export function wavHeader(sampleRate: number, channels: number, dataBytes: number): Uint8Array {
  const header = new ArrayBuffer(44)
  const view = new DataView(header)
  const text = (offset: number, value: string) => {
    for (let n = 0; n < value.length; n += 1) view.setUint8(offset + n, value.charCodeAt(n))
  }
  text(0, "RIFF")
  view.setUint32(4, 36 + dataBytes, true)
  text(8, "WAVE")
  text(12, "fmt ")
  view.setUint32(16, 16, true)
  view.setUint16(20, 1, true)
  view.setUint16(22, channels, true)
  view.setUint32(24, sampleRate, true)
  view.setUint32(28, sampleRate * channels * 2, true)
  view.setUint16(32, channels * 2, true)
  view.setUint16(34, 16, true)
  text(36, "data")
  view.setUint32(40, dataBytes, true)
  return new Uint8Array(header)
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
 * The dial or centre in a recording's name, in kHz: Fathom's `7025.000kHz`,
 * HDSDR's `_7025kHz_`, or SDR#'s `_7025000Hz_`. Null when there is none.
 */
export function dialFromName(name: string): number | null {
  const khz = /(?:^|[^0-9.])(\d{3,6}(?:\.\d+)?)\s*khz/i.exec(name)
  if (khz) return Number(khz[1])
  const hz = /(?:^|[^0-9.])(\d{6,11})\s*hz/i.exec(name)
  if (hz) return Number(hz[1]) / 1000
  return null
}

/** A stereo WAV that holds I/Q: `-iq.wav`, HDSDR `_RF.wav`, SDR# `_IQ.wav` or `baseband`. */
export function isIqWavName(name: string): boolean {
  const lower = name.toLowerCase()
  if (!lower.endsWith(".wav")) return false
  return /[-_](iq|rf)\.wav$/.test(lower) || lower.includes("baseband")
}

export class Recorder {
  readonly sampleRate: number
  readonly channels: number
  readonly startedAt: Date
  private chunks: Int16Array[] = []
  private bytes = 0
  full = false

  constructor(sampleRate: number, channels: number, startedAt = new Date()) {
    this.sampleRate = sampleRate
    this.channels = channels
    this.startedAt = startedAt
  }

  /** Samples as the worklet posts them (interleaved for I/Q). False once full. */
  push(samples: Float32Array): boolean {
    if (this.full) return false
    if (this.bytes + samples.length * 2 > RECORD_LIMIT_BYTES) {
      this.full = true
      return false
    }
    this.chunks.push(toInt16(samples))
    this.bytes += samples.length * 2
    return true
  }

  get seconds(): number {
    return this.bytes / 2 / this.channels / this.sampleRate
  }

  toBlob(): Blob {
    const parts: BlobPart[] = [wavHeader(this.sampleRate, this.channels, this.bytes) as BlobPart]
    for (const chunk of this.chunks) parts.push(chunk as BlobPart)
    return new Blob(parts, { type: "audio/wav" })
  }
}

export function formatClock(seconds: number): string {
  const whole = Math.floor(seconds)
  const minutes = Math.floor(whole / 60)
  return `${minutes}:${String(whole % 60).padStart(2, "0")}`
}
