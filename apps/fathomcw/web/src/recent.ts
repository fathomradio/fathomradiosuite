// The last minutes of the live input, kept in memory so a missed call can be
// copied again while reception goes on. A listener keeps its own and hands it
// to its page. Nothing here is sent anywhere else, and what it copies is never
// spotted.
import { infoChunk, toInt24, wavHeader } from "./recorder.ts"
import type { Channel, Keying, Spot } from "./types.ts"

export const RECENT_KEY = "fathom.recent"
/** Minutes the operator can keep. 0 keeps nothing. */
export const KEEP_MINUTES = [0, 2, 5, 10]
/** At most this much memory, so I/Q at a high rate keeps less time. */
const LIMIT_BYTES = 200 * 1024 * 1024
const WIDTH = 3

/** What the radio was set to while audio arrived. */
export type RecentTune = { dialKhz: number; pitchHz: number; sideband: string; dialReference: string }

/** Audio with one tuning, ready for the decoder. */
export type Clip = { startMs: number; seconds: number; tune: RecentTune; iq: boolean; sampleRate: number; wav: Uint8Array }

type Chunk = { packed: Uint8Array; endMs: number; tune: RecentTune }

const sameTune = (a: RecentTune, b: RecentTune) =>
  a.dialKhz === b.dialKhz && a.pitchHz === b.pitchHz && a.sideband === b.sideband && a.dialReference === b.dialReference

export function readKeep(text: string | null): number {
  const minutes = Number(text ?? 2)
  return KEEP_MINUTES.includes(minutes) ? minutes : 2
}

export class RecentAudio {
  readonly sampleRate: number
  readonly iq: boolean
  private readonly swap: boolean
  private chunks: Chunk[] = []
  private bytes = 0
  private keepSeconds: number

  constructor(sampleRate: number, iq: boolean, swap: boolean, minutes: number) {
    this.sampleRate = sampleRate
    this.iq = iq
    this.swap = iq && swap
    this.keepSeconds = minutes * 60
  }

  private get frameBytes() {
    return WIDTH * (this.iq ? 2 : 1)
  }

  get seconds(): number {
    return this.bytes / this.frameBytes / this.sampleRate
  }

  keep(minutes: number) {
    this.keepSeconds = minutes * 60
    this.trim()
  }

  /** Samples as the input gives them, interleaved for I/Q. They are copied. */
  push(samples: Float32Array, tune: RecentTune, endMs = Date.now()) {
    if (this.keepSeconds === 0 || samples.length === 0) return
    let frames = samples
    if (this.swap) {
      frames = new Float32Array(samples.length)
      for (let n = 0; n + 1 < samples.length; n += 2) {
        frames[n] = samples[n + 1]
        frames[n + 1] = samples[n]
      }
    }
    const packed = toInt24(frames)
    this.chunks.push({ packed, endMs, tune: { ...tune } })
    this.bytes += packed.length
    this.trim()
  }

  private trim() {
    const limit = Math.min(LIMIT_BYTES, this.keepSeconds * this.sampleRate * this.frameBytes)
    let drop = 0
    while (drop < this.chunks.length && this.bytes > limit) {
      this.bytes -= this.chunks[drop].packed.length
      drop += 1
    }
    if (drop > 0) this.chunks.splice(0, drop)
  }

  /** The last `seconds`, oldest first, split wherever the radio was retuned. */
  clips(seconds: number): Clip[] {
    let wanted = seconds * this.sampleRate * this.frameBytes
    let from = this.chunks.length
    while (from > 0 && wanted > 0) {
      from -= 1
      wanted -= this.chunks[from].packed.length
    }
    const out: Clip[] = []
    for (let at = from; at < this.chunks.length; ) {
      const { tune } = this.chunks[at]
      let end = at
      let bytes = 0
      while (end < this.chunks.length && sameTune(this.chunks[end].tune, tune)) bytes += this.chunks[end++].packed.length
      const length = bytes / this.frameBytes / this.sampleRate
      const startMs = this.chunks[end - 1].endMs - length * 1000
      const info = infoChunk({ chan: this.iq ? "I/Q" : "audio", startedAt: new Date(startMs) })
      const header = wavHeader(this.sampleRate, this.iq ? 2 : 1, bytes, WIDTH * 8, info)
      const wav = new Uint8Array(header.length + bytes)
      wav.set(header)
      let pos = header.length
      for (; at < end; at += 1) {
        wav.set(this.chunks[at].packed, pos)
        pos += this.chunks[at].packed.length
      }
      out.push({ startMs, seconds: length, tune, iq: this.iq, sampleRate: this.sampleRate, wav })
    }
    return out
  }
}

/** Clips from a listener: a line of JSON, then their WAV files in order. */
export function readListenerClips(body: Uint8Array): { clips: Clip[]; iqBalance: boolean } {
  const line = body.indexOf(10)
  if (line < 0) throw new Error("The listener's answer could not be read.")
  const about = JSON.parse(new TextDecoder().decode(body.subarray(0, line))) as { clips: (Omit<Clip, "wav"> & { bytes: number })[]; iqBalance: boolean }
  let at = line + 1
  const clips = about.clips.map(({ bytes, ...clip }) => {
    if (at + bytes > body.length) throw new Error("The listener's audio was cut short.")
    // Its own copy: each one is handed over to the decoder.
    const wav = body.slice(at, at + bytes)
    at += bytes
    return { ...clip, wav }
  })
  return { clips, iqBalance: about.iqBalance }
}

/** The listener's last `seconds` of input. */
export async function fetchListenerClips(seconds: number, token = "") {
  const headers: Record<string, string> = {}
  if (token) headers["x-api-token"] = token
  const response = await fetch(`/api/recent?seconds=${seconds}`, { method: "POST", headers })
  if (response.status === 401) throw new Error("This listener needs its API token before it sends audio. Enter it in Settings, Radio.")
  if (response.status === 404 || response.status === 405) throw new Error("This listener is too old to decode its recent audio again.")
  if (!response.ok) throw new Error(`The listener answered ${response.status}.`)
  return readListenerClips(new Uint8Array(await response.arrayBuffer()))
}

/** One station copied again. */
/** Filters that one signal can be copied through again, in hertz. */
export const FILTER_WIDTHS = [30, 50, 80, 120, 200]

/** `offsetHz` is its place in the audio. */
export type RecentRow = { key: string; atMs: number; rfHz: number; offsetHz: number; calls: string[]; confirmed: boolean; wpm: number; snrDb: number; text: string; keying: Keying | null; chars: { ch: string; atMs: number }[] }

/** Rows for one clip, by time. `rfAt` turns an audio frequency into the one on the air. */
export function recentRows(clip: Clip, channels: Channel[], spots: Spot[], rfAt: (offsetHz: number) => number): RecentRow[] {
  return channels
    .filter((channel) => channel.text.trim())
    .map((channel) => {
      const sure = spots.filter((spot) => spot.confirmed && Math.abs(spot.frequencyHz - channel.frequencyHz) < 30).map((spot) => spot.callsign)
      return {
        key: `${clip.startMs}:${channel.id}:${channel.frequencyHz}`,
        atMs: clip.startMs + (channel.chars?.[0]?.timeSec ?? 0) * 1000,
        rfHz: rfAt(channel.frequencyHz),
        offsetHz: channel.frequencyHz,
        calls: [...new Set([...sure, ...channel.callsigns])],
        confirmed: sure.length > 0,
        wpm: channel.wpm,
        snrDb: channel.snrDb,
        text: channel.text.trim(),
        keying: channel.keying ?? null,
        chars: (channel.chars ?? []).map(({ ch, timeSec }) => ({ ch, atMs: clip.startMs + timeSec * 1000 })),
      }
    })
    .sort((a, b) => a.atMs - b.atMs)
}
