// Alerts for spots worth working. The page decides from the same rows the
// spot list shows, so an ignored station never alerts. An alert changes
// nothing: it does not select, draft, tune or log.

import { modeGroup } from "./bus.ts"
import type { RosterRow } from "./rules.ts"

export const ALERT_KINDS = [
  ["watched", "Watched stations"],
  ["ever", "Something never worked before"],
  ["needed", "Other needed stations"],
  ["activations", "Parks and summits not worked today"],
] as const
export type AlertKind = (typeof ALERT_KINDS)[number][0]

export const ALERT_WHERE = [
  ["all", "every band"],
  ["band", "the radio's band"],
  ["bandMode", "the radio's band and kind of mode"],
] as const
export type AlertWhere = (typeof ALERT_WHERE)[number][0]

export type AlertSettings = {
  on: boolean
  kinds: AlertKind[]
  /** Which spots count, by the radio. Without one, all do. */
  where: AlertWhere
  sound: boolean
  speak: boolean
  /** 0 to 1. */
  volume: number
  /** Minutes before a station that is still spotted alerts again. 0 for once. */
  again: number
}

export const NO_ALERTS: AlertSettings = { on: false, kinds: ["watched", "ever"], where: "all", sound: true, speak: false, volume: 0.5, again: 0 }

const ALERTS_KEY = "fathomlogger.spots.alerts"

export function readAlerts(store: Pick<Storage, "getItem">): AlertSettings {
  try {
    const saved = JSON.parse(store.getItem(ALERTS_KEY) ?? "{}") as Partial<AlertSettings> | null
    const number = (value: unknown, low: number, high: number, other: number) =>
      typeof value === "number" && value >= low && value <= high ? value : other
    return {
      on: saved?.on === true,
      kinds: Array.isArray(saved?.kinds) ? ALERT_KINDS.map(([k]) => k).filter((k) => saved.kinds!.includes(k)) : NO_ALERTS.kinds,
      where: ALERT_WHERE.find(([w]) => w === saved?.where)?.[0] ?? "all",
      sound: saved?.sound !== false,
      speak: saved?.speak === true,
      volume: number(saved?.volume, 0, 1, NO_ALERTS.volume),
      again: number(saved?.again, 0, 240, 0),
    }
  } catch {
    return NO_ALERTS
  }
}

export function saveAlerts(store: Pick<Storage, "setItem">, settings: AlertSettings): void {
  store.setItem(ALERTS_KEY, JSON.stringify(settings))
}

export type Alert = {
  kind: AlertKind
  call: string
  band: string
  mode: string
  mhz: string
  why: string
}

/** `new grid` was never worked anywhere. `new grid on 20M` and `unconfirmed grid` were. */
const everNew = (need: string) => need.startsWith("new ") && !need.includes(" on ")

/** The most important reason to alert for a spot, or null. */
export function alertFor(s: RosterRow, kinds: AlertKind[]): Alert | null {
  if (s.dupe || s.mine) return null
  const make = (kind: AlertKind, why: string): Alert => ({ kind, call: s.call, band: s.band ?? "", mode: s.mode, mhz: s.mhz, why })
  const ever = s.needs.filter(everNew)
  const active = s.activations.filter((a) => a.reference && a.status !== "today")
  if (kinds.includes("ever") && ever.length) return make("ever", ever.join(", "))
  if (kinds.includes("watched") && s.watched.length) return make("watched", `watched: ${s.watched.join(", ")}`)
  if (kinds.includes("needed") && s.needs.length) return make("needed", s.needs.join(", "))
  if (kinds.includes("activations") && active.length) return make("activations", active.map((a) => a.reference).join(", "))
  return null
}

/** One alert for each station, band and mode, whatever its frequency. */
const keyOf = (s: Pick<RosterRow, "call" | "band" | "mode">) => `${s.call} ${s.band ?? ""} ${s.mode}`

/** When each station last alerted, and what for. */
export type Fired = Map<string, { at: number; kind: AlertKind }>

/** An alert on the screen. `at` is the UTC time. */
export type Notice = { id: number; at: string; text: string }

const rank = (kind: AlertKind) => ["ever", "watched", "needed", "activations"].indexOf(kind)

/** The radio's band and mode, when they are known. */
export type Dial = { band: string; mode: string } | null

const inPlace = (s: RosterRow, where: AlertWhere, dial: Dial) =>
  where === "all" || !dial || (s.band === dial.band && (where === "band" || !s.mode || modeGroup(s.mode) === modeGroup(dial.mode)))

/** The alerts due now, the most important first. Notes them in `fired`. */
export function newAlerts(rows: RosterRow[], settings: AlertSettings, fired: Fired, now: number, dial: Dial = null): Alert[] {
  if (!settings.on) return []
  const due: Alert[] = []
  for (const s of rows) {
    const alert = inPlace(s, settings.where, dial) ? alertFor(s, settings.kinds) : null
    if (!alert) continue
    const last = fired.get(keyOf(s))
    // A station that turns out to matter more alerts again.
    const better = last !== undefined && rank(alert.kind) < rank(last.kind)
    // To repeat, it must have been heard since the last alert.
    const again = last !== undefined && settings.again > 0 && now - last.at >= settings.again * 60_000 && s.heardMs > last.at
    if (last && !better && !again) continue
    fired.set(keyOf(s), { at: now, kind: alert.kind })
    due.push(alert)
  }
  return due.sort((a, b) => rank(a.kind) - rank(b.kind))
}

const where = (a: Alert) => [a.mhz, a.mode].filter(Boolean).join(" ")

/** One line for the notice, whether one station arrived or several. */
export function alertText(alerts: Alert[]): string {
  const [first] = alerts
  if (alerts.length === 1) return `${first.call} ${where(first)}: ${first.why}`
  const shown = alerts.slice(0, 5).map((a) => `${a.call} ${where(a)}`).join(", ")
  return `${alerts.length} stations: ${shown}${alerts.length > 5 ? " and more" : ""}`
}

/** The same for a voice, which reads a call letter by letter. */
export function spokenText(alerts: Alert[]): string {
  const [first] = alerts
  const spelled = first.call.replace(/\//g, " stroke ").split(" ").map((w) => (w === "stroke" ? w : [...w].join(" "))).join(" ")
  const band = first.band.replace(/CM$/, " centimeters").replace(/M$/, " meters")
  const one = `${spelled}, ${band}, ${first.why}`
  return alerts.length === 1 ? one : `${alerts.length} stations. ${one}`
}

/** Notes for each kind, as hertz and seconds, so they can be told apart. */
export const TONES: Record<AlertKind, readonly (readonly [number, number])[]> = {
  ever: [[660, 0.12], [880, 0.12], [1175, 0.2]],
  watched: [[880, 0.12], [880, 0.12]],
  needed: [[660, 0.18]],
  activations: [[880, 0.1], [660, 0.16]],
}

let audio: AudioContext | null = null

/** Play the notes for `kind`. False when the system will not play sound. */
export async function playAlert(kind: AlertKind, volume: number): Promise<boolean> {
  if (typeof AudioContext === "undefined") return false
  audio ??= new AudioContext()
  // The window may refuse sound until the operator has clicked something.
  if (audio.state !== "running") await Promise.race([audio.resume(), new Promise((done) => setTimeout(done, 300))])
  if (audio.state !== "running") return false
  let at = audio.currentTime + 0.02
  for (const [hz, seconds] of TONES[kind]) {
    const tone = audio.createOscillator()
    const level = audio.createGain()
    tone.frequency.value = hz
    // Short ramps keep each note from clicking.
    level.gain.setValueAtTime(0, at)
    level.gain.linearRampToValueAtTime(volume * 0.4, at + 0.01)
    level.gain.setValueAtTime(volume * 0.4, at + seconds - 0.03)
    level.gain.linearRampToValueAtTime(0, at + seconds)
    tone.connect(level).connect(audio.destination)
    tone.start(at)
    tone.stop(at + seconds)
    at += seconds + 0.05
  }
  return true
}

/**
 * The voice to use, or undefined. Some systems also list voices that send the
 * words to a service, and those are never used.
 */
export function localVoice<V extends { localService: boolean; default: boolean }>(voices: readonly V[]): V | undefined {
  const local = voices.filter((v) => v.localService)
  return local.find((v) => v.default) ?? local[0]
}

const voice = () => (typeof speechSynthesis === "undefined" ? undefined : localVoice(speechSynthesis.getVoices()))

export const canSpeak = (): boolean => voice() !== undefined

export function speakAlert(text: string, volume: number): boolean {
  const chosen = voice()
  if (!chosen) return false
  // A newer alert replaces one still waiting to be read.
  speechSynthesis.cancel()
  const said = new SpeechSynthesisUtterance(text)
  said.voice = chosen
  said.lang = chosen.lang
  said.volume = volume
  speechSynthesis.speak(said)
  return true
}
