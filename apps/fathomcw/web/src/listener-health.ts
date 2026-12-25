// What a listener reports at /api/health: its input, decoder and memory.
// A page served by a listener polls it to show a stopped input and to fill
// Settings → Diagnostics.

import { describeSource } from "./status-line.ts"

export type ListenerHealth = {
  source?: string
  sourceState?: string
  /** This device may send CW from the page. */
  maySend?: boolean
  sourceError?: string | null
  lastSampleAgeMs?: number | null
  audio?: { state?: string; device?: string | null; sampleRate?: number | null; error?: string | null }
  cat?: { state?: string; link?: string | null; frequencyHz?: number | null; mode?: string | null; error?: string | null }
  decoder?: {
    behindSec?: number
    droppedSec?: number
    load?: number
    workers?: number
    channels?: number
    blockMsAvg?: number
    blockMsPeak?: number
  } | null
  /** I/Q input only: the balance setting and the rejection before correction. */
  iqBalance?: { on?: boolean; rejectionDb?: number | null; correcting?: boolean } | null
  /** What Copy again can reach back to. */
  recent?: { keepMinutes?: number; seconds?: number } | null
  /** One for each I/Q stream the listener reads. */
  bands?: { address?: string; centerKhz?: number | null; sliceKhz?: number | null; sampleRate?: number | null; state?: string; shown?: boolean; overloaded?: boolean }[]
  memory?: { rssMb?: number; peakRssMb?: number } | null
  telnet?: { address?: string; clients?: number; stopped?: boolean }
}

/** Samples older than this mean the input has stopped. A healthy listener can go about 4 s between sample stamps. */
export const INPUT_STALE_MS = 6000

export async function readListenerHealth(token = ""): Promise<ListenerHealth | null> {
  try {
    const headers: Record<string, string> = {}
    if (token) headers["x-api-token"] = token
    const response = await fetch("/api/health", { headers, signal: AbortSignal.timeout(2500) })
    if (!response.ok) return null
    const type = response.headers.get("content-type") ?? ""
    if (!type.includes("json")) return null
    return (await response.json()) as ListenerHealth
  } catch {
    return null
  }
}

/**
 * Why the listener's input is not delivering audio, or null when it is.
 * A listener started with no source ("idle" with no error) has nothing to stop.
 */
export function inputProblem(health: ListenerHealth | null): string | null {
  if (!health) return null
  const state = health.sourceState ?? ""
  if (state === "idle" && !health.sourceError && (health.source === "idle" || !health.source)) return null
  const age = health.lastSampleAgeMs
  const stale = typeof age === "number" && age > INPUT_STALE_MS
  if (state === "running" && !stale) return null
  const why = health.sourceError || (state && state !== "running" ? state : stale ? `no audio for ${Math.round((age ?? 0) / 1000)} s` : "")
  return why ? `Input stopped: ${why}` : "Input stopped"
}

/** The bands to choose from for the page's picture, or none when there is only one. */
export function bandChoices(health: ListenerHealth | null): { index: number; label: string; shown: boolean }[] {
  const bands = health?.bands ?? []
  if (bands.length < 2) return []
  return bands.map((band, index) => {
    const khz = band.centerKhz ?? band.sliceKhz
    const where = typeof khz === "number" ? `${khz.toFixed(1)} kHz` : band.address ?? `band ${index + 1}`
    const width = typeof band.sampleRate === "number" ? `, ${Math.round(band.sampleRate / 1000)} kHz wide` : ""
    const why = band.state && band.state !== "running" ? ` (${band.state})` : ""
    return { index, label: `${where}${width}${why}`, shown: band.shown === true }
  })
}

/** The banner while a receiver behind an I/Q stream is overloaded, or null. */
export function overloadBanner(health: ListenerHealth | null): string | null {
  const over = (health?.bands ?? []).filter((band) => band.overloaded)
  if (!over.length) return null
  const where = over.map((band) => (typeof band.centerKhz === "number" ? `${band.centerKhz.toFixed(1)} kHz` : band.address ?? "?"))
  return `Receiver overloaded (${[...new Set(where)].join(", ")}). Stations can show where there are none. Turn its gain down.`
}

/** Whole seconds since the last sample, or null when the listener did not say. */
function silentSeconds(health: ListenerHealth | null): number | null {
  const age = health?.lastSampleAgeMs
  return typeof age === "number" && Number.isFinite(age) && age >= 0 ? Math.round(age / 1000) : null
}

/** The live summary while the input is stalled: "Live · no audio for 7 s". */
export function noAudioSummary(health: ListenerHealth | null, source = ""): string {
  const seconds = silentSeconds(health)
  const name = health?.source || source
  const from = name && name !== "idle" ? ` (${describeSource(name)})` : ""
  return seconds ? `Live · no audio for ${seconds} s${from}` : `Live · no audio${from}`
}

/**
 * The banner for a stopped input, e.g. "No audio for 7 s (audio from stdin).
 * Check the sound card, cable or radio." An input error is named in place of
 * the time.
 */
export function inputStoppedBanner(health: ListenerHealth | null, source = ""): string {
  const seconds = silentSeconds(health)
  const name = health?.source || source
  const from = name && name !== "idle" ? ` (${describeSource(name)})` : ""
  const error = health?.sourceError?.trim()
  const reason = error ? `No audio: ${error.replace(/\.$/, "")}` : seconds ? `No audio for ${seconds} s` : "No audio"
  return `${reason}${from}. Check the sound card, cable or radio.`
}

const fixed = (value: number | null | undefined, digits: number) =>
  typeof value === "number" && Number.isFinite(value) ? value.toFixed(digits) : "?"

/** One line on the I/Q input's mirror images. The rejection is what the input measures before any correction. */
export function iqBalanceLine(on: boolean, iq: { rejectionDb: number | null; correcting: boolean } | null | undefined): string {
  const measured = iq?.rejectionDb == null ? "not measured yet" : `${fixed(iq.rejectionDb, 1)} dB before correction`
  const state = !on ? "off" : iq?.correcting ? "on, correcting" : "on, not correcting"
  return `I/Q balance: ${state}. Image rejection ${measured}`
}

/** The Diagnostics lines for a listener page, in place of the browser decoder's. */
export function listenerDiagnostics(health: ListenerHealth | null): string[] {
  if (!health) return ["Listener", "  not answering"]
  const lines = ["Listener"]
  const age = health.lastSampleAgeMs
  lines.push(`  input: ${health.source ?? "?"}, ${health.sourceState ?? "?"}${health.sourceError ? ` (${health.sourceError})` : ""}`)
  lines.push(`  last sample: ${typeof age === "number" ? `${fixed(age / 1000, 1)} s ago` : "?"}`)
  if (health.audio?.state && health.audio.state !== "off") {
    lines.push(`  sound card: ${health.audio.device ?? "default"}, ${health.audio.state}${health.audio.sampleRate ? ` at ${health.audio.sampleRate} Hz` : ""}${health.audio.error ? ` (${health.audio.error})` : ""}`)
  }
  const d = health.decoder
  if (d) {
    lines.push(`  decoder: ${d.channels ?? "?"} channels, ${d.workers ?? "?"} workers, load ${fixed(d.load, 2)}`)
    lines.push(`  behind ${fixed(d.behindSec, 2)} s, dropped ${fixed(d.droppedSec, 1)} s, block ${fixed(d.blockMsAvg, 1)} ms avg / ${fixed(d.blockMsPeak, 1)} ms peak`)
  } else {
    lines.push("  decoder: not running")
  }
  for (const band of health.bands ?? []) {
    lines.push(`  I/Q stream ${band.address ?? "?"}: ${typeof band.centerKhz === "number" ? `${band.centerKhz.toFixed(1)} kHz` : "no frequency"}${band.overloaded ? ", overloaded" : ""}`)
  }
  const iq = health.iqBalance
  if (iq) lines.push(`  ${iqBalanceLine(iq.on === true, { rejectionDb: iq.rejectionDb ?? null, correcting: iq.correcting === true })}`)
  if (health.memory) lines.push(`  memory: ${fixed(health.memory.rssMb, 1)} MB, peak ${fixed(health.memory.peakRssMb, 1)} MB`)
  const cat = health.cat
  if (cat) {
    lines.push(`  CAT: ${cat.state ?? "?"}${cat.link ? ` (${cat.link})` : ""}${cat.frequencyHz ? `, ${fixed(cat.frequencyHz / 1000, 3)} kHz ${cat.mode ?? ""}` : ""}`.trimEnd())
    if (cat.error) lines.push(`  CAT error: ${cat.error}`)
  }
  if (health.telnet) lines.push(`  spot port: ${health.telnet.address ?? "?"}, ${health.telnet.clients ?? 0} loggers${health.telnet.stopped ? ", held (SKIMMER/STOP)" : ""}`)
  return lines
}
