// Alerts for spots worth working. The page decides from the same rows the
// spot list shows, so an ignored station never alerts. An alert changes
// nothing: it does not select, draft, tune or log.

import { gridsSpelled, localVoice, readSpeech, spelled, USUAL_SPEECH, type Speech, type Spelling } from "./speech.ts"
import { playWaves, readTone, waves, type Sound, type Wave } from "./sounds.ts"
import { BANDS } from "./bandmap.ts"
import { modeGroup } from "./bus.ts"
import { needsEntity, reachText } from "./reach.ts"
import { feedsOf } from "./roster.ts"
import { FEEDS, type Feed, type RosterRow } from "./rules.ts"

export const ALERT_KINDS = [
  ["callers", "Stations calling you"],
  ["reach", "Needed countries where you are heard now"],
  ["watched", "Watched stations"],
  ["ever", "Something never worked before"],
  ["both", "Park to park and summit to summit, while you are at one"],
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

export const MODE_GROUPS = ["CW", "Phone", "Digital"] as const

/** Which alerts to give, and how. */
export type AlertChoice = {
  kinds: AlertKind[]
  /** The reasons that highlight a spot in the lists, also with alerts off. */
  marks: AlertKind[]
  sound: boolean
  speak: boolean
}

/** A choice of its own for a band, a kind of mode, or both. "" is any. */
export type AlertProfile = AlertChoice & { band: string; group: "" | (typeof MODE_GROUPS)[number]; /** Where spots come from, or any. */ feed?: Feed }

export type AlertSettings = {
  on: boolean
  kinds: AlertKind[]
  marks: AlertKind[]
  /** Which spots count, by the radio. Without one, all do. */
  where: AlertWhere
  sound: boolean
  speak: boolean
  /** Sounds chosen from the library, by kind. */
  tones: Partial<Record<AlertKind, Sound>>
  /** A short sound when a contact is in the log, also with alerts off. */
  logged: boolean
  /** No sound and no speech from this window, whatever else is chosen. */
  mute: boolean
  /** Bring the station of an alert to the middle of the map while the map is open. */
  center: boolean
  /** 0 to 1, for the sounds. */
  volume: number
  /** The sound output for the sounds, or empty for the computer's usual one. */
  output: string
  speech: Speech
  /** Minutes before a station that is still spotted alerts again. 0 for once. */
  again: number
  /** The operator's own words for one station, or empty for the usual ones. See `WORDS`. */
  words: string
  profiles: AlertProfile[]
}

/** The value of `again` for an alert on every decode. Three seconds is shorter than most periods. */
export const EACH_TIME = 0.05

export const NO_ALERTS: AlertSettings = { on: false, kinds: ["callers", "reach", "watched", "ever", "both"], marks: [], where: "all", sound: true, speak: false, logged: false, mute: false, tones: {}, center: false, volume: 0.5, output: "", speech: USUAL_SPEECH, again: 0, words: "", profiles: [] }

/** The choice for a band and mode. Both named beats a band, which beats a mode, which beats a feed. */
export function choiceFor(settings: AlertSettings, band: string | null, mode: string, sources: string[] = []): AlertChoice {
  const group = modeGroup(mode)
  const weight = (p: AlertProfile) => (p.band ? 4 : 0) + (p.group ? 2 : 0) + (p.feed ? 1 : 0)
  const fits = settings.profiles.filter((p) => (!p.band || p.band === band) && (!p.group || p.group === group) && (!p.feed || sources.includes(p.feed)))
  return fits.reduce<AlertProfile | null>((best, p) => (best && weight(best) >= weight(p) ? best : p), null) ?? settings
}

export const profileName = (p: Pick<AlertProfile, "band" | "group" | "feed">) => [p.band, p.group, p.feed && FEEDS.find(([f]) => f === p.feed)![1]].filter(Boolean).join(" ") || "every band"

const kindsOf = (saved: unknown, other: AlertKind[]) =>
  Array.isArray(saved) ? ALERT_KINDS.map(([k]) => k).filter((k) => saved.includes(k)) : other

function profilesOf(saved: unknown): AlertProfile[] {
  if (!Array.isArray(saved)) return []
  const profiles = saved.flatMap((p: Partial<AlertProfile> | null): AlertProfile[] => {
    const band = typeof p?.band === "string" && p.band in BANDS ? p.band : ""
    const group = MODE_GROUPS.find((g) => g === p?.group) ?? ""
    const feed = FEEDS.find(([f]) => f && f === p?.feed)?.[0]
    return band || group || feed ? [{ band, group, ...(feed && { feed }), kinds: kindsOf(p?.kinds, []), marks: kindsOf(p?.marks, []), sound: p?.sound !== false, speak: p?.speak === true }] : []
  })
  return profiles.filter((p, at) => profiles.findIndex((other) => profileName(other) === profileName(p)) === at)
}

const ALERTS_KEY = "fathomlogger.spots.alerts"

export function readAlerts(store: Pick<Storage, "getItem">): AlertSettings {
  try {
    const saved = JSON.parse(store.getItem(ALERTS_KEY) ?? "{}") as Partial<AlertSettings> | null
    const number = (value: unknown, low: number, high: number, other: number) =>
      typeof value === "number" && value >= low && value <= high ? value : other
    const volume = number(saved?.volume, 0, 1, NO_ALERTS.volume)
    return {
      on: saved?.on === true,
      kinds: kindsOf(saved?.kinds, NO_ALERTS.kinds),
      marks: kindsOf(saved?.marks, []),
      where: ALERT_WHERE.find(([w]) => w === saved?.where)?.[0] ?? "all",
      sound: saved?.sound !== false,
      speak: saved?.speak === true,
      tones: Object.fromEntries(ALERT_KINDS.flatMap(([k]) => {
        const tone = readTone(saved?.tones?.[k])
        return tone ? [[k, tone]] : []
      })),
      logged: saved?.logged === true,
      mute: saved?.mute === true,
      center: saved?.center === true,
      volume,
      output: typeof saved?.output === "string" ? saved.output : "",
      speech: readSpeech(saved?.speech, volume),
      again: number(saved?.again, 0, 240, 0),
      words: typeof saved?.words === "string" ? saved.words.slice(0, 200) : "",
      profiles: profilesOf(saved?.profiles),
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
  entity: string
  reference: string
  comment: string
  sources: string[]
}

/** `new grid` was never worked anywhere. `new grid on 20M` and `unconfirmed grid` were. */
export const everNew = (need: string) => need.startsWith("new ") && !need.includes(" on ") && !need.endsWith(", perhaps")

/** The most important reason to alert for a spot, or null. */
export function alertFor(s: RosterRow, kinds: AlertKind[]): Alert | null {
  if (s.mine) return null
  const make = (kind: AlertKind, why: string): Alert => ({ kind, call: s.call, band: s.band ?? "", mode: s.mode, mhz: s.mhz, why,
    entity: s.entity ?? "", reference: s.activations.map((a) => a.reference ?? "").filter(Boolean).join(" "), comment: s.comment, sources: s.sources,
  })
  // Someone calling is worth knowing about, worked before or not.
  if (kinds.includes("callers") && s.exchange === "calling you") return make("callers", "calling you")
  if (s.dupe) return null
  const ever = s.needs.filter(everNew)
  const active = s.activations.filter((a) => a.reference && a.status !== "today")
  const entity = s.reach ? needsEntity(s.needs) : undefined
  if (kinds.includes("reach") && entity) return make("reach", `${entity}, ${reachText(s)}`)
  if (kinds.includes("ever") && ever.length) return make("ever", ever.join(", "))
  if (kinds.includes("both") && s.both && active.length) return make("both", `${s.both}, ${active.map((a) => a.reference).join(", ")}`)
  if (kinds.includes("watched") && s.watched.length) return make("watched", `watched: ${s.watched.join(", ")}`)
  if (kinds.includes("needed") && s.needs.length) return make("needed", s.needs.join(", "))
  if (kinds.includes("activations") && active.length) return make("activations", active.map((a) => a.reference).join(", "))
  return null
}

/** Why a spot is highlighted on its band and mode, or null. */
export const markFor = (s: RosterRow, settings: AlertSettings): string | null =>
  alertFor(s, choiceFor(settings, s.band, s.mode, s.sources).marks)?.why ?? null

/** One alert for each station, band and mode, whatever its frequency. */
const keyOf = (s: Pick<RosterRow, "call" | "band" | "mode">) => `${s.call} ${s.band ?? ""} ${s.mode}`

/** When each station last alerted, and what for. */
export type Fired = Map<string, { at: number; kind: AlertKind }>

/** The stations that have alerted, the latest first. */
export const firedList = (fired: Fired) => [...fired].map(([key, { at, kind }]) => ({ key, at, kind })).sort((a, b) => b.at - a.at)

/** An alert on the screen. `at` is the UTC time. */
export type Notice = { id: number; at: string; text: string; spot?: { call: string; band: string; mode: string } }

const rank = (kind: AlertKind) => ["callers", "reach", "ever", "both", "watched", "needed", "activations"].indexOf(kind)

/** The radio's band and mode, when they are known. */
export type Dial = { band: string; mode: string } | null

const inPlace = (s: RosterRow, where: AlertWhere, dial: Dial) =>
  where === "all" || !dial || (s.band === dial.band && (where === "band" || !s.mode || modeGroup(s.mode) === modeGroup(dial.mode)))

/** The alerts due now, the most important first. Notes them in `fired`. */
export function newAlerts(rows: RosterRow[], settings: AlertSettings, fired: Fired, now: number, dial: Dial = null): Alert[] {
  if (!settings.on) return []
  const due: Alert[] = []
  for (const s of rows) {
    const alert = inPlace(s, settings.where, dial) ? alertFor(s, choiceFor(settings, s.band, s.mode, s.sources).kinds) : null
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

/** What the operator's own words can take in, such as `{call} on {band}`. */
export const WORDS = ["call", "band", "mode", "mhz", "why", "entity", "reference", "comment"] as const

/** `words` with what the alert says in place of each `{name}`. Anything else stays as typed. */
export function fill(words: string, alert: Alert): string {
  return words.replace(/\{(\w+)\}/g, (typed, name: string) => (WORDS.some((w) => w === name) ? alert[name as (typeof WORDS)[number]] : typed)).replace(/\s+/g, " ").trim()
}

/** One line for the notice, whether one station arrived or several. */
export function alertText(alerts: Alert[], words = ""): string {
  const [first] = alerts
  if (alerts.length === 1 && words.trim()) return fill(words, first)
  if (alerts.length === 1) return `${first.call} ${where(first)}: ${first.why}`
  const shown = alerts.slice(0, 5).map((a) => `${a.call} ${where(a)}`).join(", ")
  return `${alerts.length} stations: ${shown}${alerts.length > 5 ? " and more" : ""}`
}

/** The alerts as a phone gets them, each with the feeds it came from. */
export const phoneLines = (alerts: Alert[], words = "") =>
  alerts.map((a) => ({ text: alertText([a], words), ...feedsOf(a.sources) }))

/** The same for a voice, which spells a call and any grid. */
export function spokenText(alerts: Alert[], words = "", how: Spelling = "letters"): string {
  const [first] = alerts
  const call = spelled(first.call, how)
  const band = first.band.replace(/CM$/, " centimeters").replace(/M$/, " meters")
  const why = gridsSpelled(first.why, how)
  const one = words.trim() ? fill(words, { ...first, call, band, why, comment: gridsSpelled(first.comment, how) }) : `${call}, ${band}, ${why}`
  return alerts.length === 1 ? one : `${alerts.length} stations. ${one}`
}

/** Notes for each kind, as hertz and seconds, so they can be told apart. */
export const TONES: Record<AlertKind, readonly (readonly [number, number])[]> = {
  callers: [[1175, 0.1], [880, 0.1], [1175, 0.2]],
  reach: [[880, 0.1], [1175, 0.1], [1568, 0.2]],
  ever: [[660, 0.12], [880, 0.12], [1175, 0.2]],
  both: [[660, 0.1], [660, 0.1], [990, 0.2]],
  watched: [[880, 0.12], [880, 0.12]],
  needed: [[660, 0.18]],
  activations: [[880, 0.1], [660, 0.16]],
}

/** A sound file of the operator's, kept on this computer. */
export type OwnSound = { name: string; data: string }
/** Large enough for a few seconds, small enough for the window's own storage. */
export const SOUND_BYTES = 400_000
const soundKey = (kind: AlertKind) => `fathomlogger.spots.sound.${kind}`

export function ownSound(store: Pick<Storage, "getItem">, kind: AlertKind): OwnSound | null {
  try {
    const saved = JSON.parse(store.getItem(soundKey(kind)) ?? "null") as Partial<OwnSound> | null
    return typeof saved?.name === "string" && typeof saved.data === "string" ? { name: saved.name, data: saved.data } : null
  } catch {
    return null
  }
}

/** Keep a sound for a kind of alert, or forget it with null. */
export function keepSound(store: Pick<Storage, "setItem" | "removeItem">, kind: AlertKind, sound: OwnSound | null): void {
  if (sound) store.setItem(soundKey(kind), JSON.stringify(sound))
  else store.removeItem(soundKey(kind))
}

/** Seconds an own sound may last. A longer one is cut off. */
const OWN_SECONDS = 8

const bytesOf = (data: string) => Uint8Array.from(atob(data), (c) => c.charCodeAt(0)).buffer

async function playOwn(on: BaseAudioContext, data: string, volume: number): Promise<boolean> {
  try {
    const source = on.createBufferSource()
    const level = on.createGain()
    source.buffer = await on.decodeAudioData(bytesOf(data))
    level.gain.value = volume
    source.connect(level).connect(on.destination)
    source.start(0, 0, OWN_SECONDS)
    return true
  } catch {
    return false
  }
}

/** Read a chosen file, or say why it cannot be used. */
export async function readSound(file: File): Promise<OwnSound> {
  if (file.size > SOUND_BYTES) throw new Error(`${file.name} is too large. Use up to ${SOUND_BYTES / 1000} kB`)
  const bytes = new Uint8Array(await file.arrayBuffer())
  let text = ""
  for (const byte of bytes) text += String.fromCharCode(byte)
  const data = btoa(text)
  audio ??= new AudioContext()
  try {
    await audio.decodeAudioData(bytesOf(data))
  } catch {
    throw new Error(`${file.name} is not a sound this computer can play`)
  }
  return { name: file.name, data }
}

let audio: AudioContext | null = null
let hushed = false
let muted = false

/** The way to an output that the operator chose. */
export type Chosen = { play(data: string): Promise<void>; quiet(on: boolean): Promise<void> }
let chosen: Chosen | null = null

/** Play on this output from now on, or on the usual one with null. */
export function playOn(output: Chosen | null) {
  chosen = output
  tellQuiet()
}

const tellQuiet = () => void chosen?.quiet(hushed || muted).catch(() => {})

const CHOSEN_RATE = 48_000

/** Samples as the shell takes them: 16 bit, low byte first, as base64. */
export function packed(samples: Float32Array): string {
  const bytes = new DataView(new ArrayBuffer(samples.length * 2))
  samples.forEach((s, i) => bytes.setInt16(i * 2, Math.round(Math.max(-1, Math.min(1, s)) * 32767), true))
  let text = ""
  for (let i = 0; i < bytes.byteLength; i += 0x8000) text += String.fromCharCode(...new Uint8Array(bytes.buffer, i, Math.min(0x8000, bytes.byteLength - i)))
  return btoa(text)
}

/** Make the sound without playing it, and send it to the chosen output. */
async function playChosen(to: Chosen, seconds: number, make: (on: BaseAudioContext) => Promise<unknown> | void): Promise<boolean> {
  if (typeof OfflineAudioContext === "undefined") return false
  const on = new OfflineAudioContext(1, Math.ceil(seconds * CHOSEN_RATE), CHOSEN_RATE)
  await make(on)
  const made = await on.startRendering()
  // It may have been silenced meanwhile.
  if (!hushed && !muted) await to.play(packed(made.getChannelData(0)))
  return true
}

const lasts = (sound: Wave[]) => Math.max(...sound.map((w) => w.to)) + 0.05

/** While speaking keys the radio, no alert makes a sound: the microphone would send it. */
export function hushAlerts(on: boolean) {
  hushed = on
  tellQuiet()
  if (on) cutOff()
}

/** The operator's own switch for every sound and word of this window. */
export function muteSounds(on: boolean) {
  muted = on
  tellQuiet()
  if (on) cutOff()
}

/** Ends a sound that is still going. */
function cutOff() {
  void audio?.suspend()
  if (typeof speechSynthesis !== "undefined") speechSynthesis.cancel()
}

/** The way to the speaker, or nothing when the system will not play sound. */
async function ready(): Promise<AudioContext | null> {
  if (typeof AudioContext === "undefined") return null
  audio ??= new AudioContext()
  // The window may refuse sound until the operator has clicked something.
  if (audio.state !== "running") await Promise.race([audio.resume(), new Promise((done) => setTimeout(done, 300))])
  // It may have been silenced while it was asked.
  if (hushed || muted) cutOff()
  return audio.state === "running" ? audio : null
}

const notes = (all: readonly (readonly [number, number])[]) => {
  let at = 0
  return all.map(([hz, seconds]) => {
    const from = at
    at += seconds + 0.05
    return { from, to: from + seconds, hz, level: 0.4, wave: "sine" as const, rings: false }
  })
}

/** Two short notes for a contact that is in the log. */
export async function playLogged(volume: number): Promise<boolean> {
  if (hushed || muted) return true
  const sound = notes([[784, 0.06], [1047, 0.1]])
  if (chosen) return playChosen(chosen, lasts(sound), (on) => playWaves(on, sound, volume))
  const on = await ready()
  if (on) playWaves(on, sound, volume)
  return !!on || hushed || muted
}

/** Play the operator's own file for `kind`, or else `tone`, or else the usual notes. False when the system will not play sound. */
export async function playAlert(kind: AlertKind, volume: number, tone: Sound | undefined = undefined, store: Pick<Storage, "getItem"> = localStorage): Promise<boolean> {
  if (hushed || muted) return true
  const own = ownSound(store, kind)
  // The usual notes, when none is chosen from the library.
  const sound = tone ? waves(tone) : notes(TONES[kind])
  const make = async (on: BaseAudioContext) => {
    if (!own || !(await playOwn(on, own.data, volume))) playWaves(on, sound, volume)
  }
  if (chosen) return playChosen(chosen, own ? OWN_SECONDS : lasts(sound), make)
  const on = await ready()
  if (!on) return hushed || muted
  await make(on)
  return true
}

const voice = (name = "") => (typeof speechSynthesis === "undefined" ? undefined : localVoice(speechSynthesis.getVoices(), name))

export const canSpeak = (): boolean => voice() !== undefined

export function speakAlert(text: string, speech: Speech): boolean {
  if (hushed || muted) return true
  const chosen = voice(speech.voice)
  if (!chosen) return false
  // A newer alert replaces one still waiting to be read.
  speechSynthesis.cancel()
  const said = new SpeechSynthesisUtterance(text)
  Object.assign(said, { voice: chosen, lang: chosen.lang, volume: speech.volume, rate: speech.rate, pitch: speech.pitch })
  speechSynthesis.speak(said)
  return true
}
