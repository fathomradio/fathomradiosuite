// What the page keeps between visits, on this device only.

import type { Parcel } from "./digital.ts"
import type { Offer } from "./decodes.ts"
import { HELL } from "./strips.ts"
import { GUIDES_S, LOWS_HZ, SPEEDS } from "./raster.ts"
import type { Contest, Depth, Detail, Order, Reading, Ready, Source, Turn } from "./api.ts"
import { EVENT_SHOWS, type EventShow } from "./events.ts"
import { isChart } from "./faxplan.ts"
import { REGIONS, type Region } from "./plan.ts"
import { SPANS_HZ } from "./scope.ts"
import { AGES_MIN, type Units } from "./stations.ts"

/** What a mode keeps for itself: where to listen, and how the waterfall looks. */
/** How far up the waterfall goes. The last ones are for FT8 and FT4 with a wide receiver, which are also read that far. */
export const TOPS_HZ = [3000, 4000, 6000, 9000]
export const topsOf = (mode: string) => TOPS_HZ.filter((hz) => hz <= 4000 || isPeriods(mode))

const OWN = ["centerHz", "reverse", "topHz", "floorDb", "spanDb"] as const
type Own = Pick<Settings, (typeof OWN)[number]>

/** Where audio comes from and goes to. Modes share it, or keep their own. */
const SOUND = ["source", "device", "streamName", "output", "gainDb", "secondDial"] as const
export type Sound = Pick<Settings, (typeof SOUND)[number]>
const soundOf = (s: Sound) => Object.fromEntries(SOUND.map((key) => [key, s[key]])) as Sound
const SHARED = ""

export type Settings = {
  /** The sound of the modes with their own, and under "" the shared one while such a mode is chosen. */
  sounds: Record<string, Sound>
  /** Decibels added to what the decoders hear. */
  gainDb: number
  /** The audio is that of the radio's second dial. Nothing is sent then. */
  secondDial: boolean
  /** What each mode had when it was last used. */
  own: Record<string, Own>
  source: "device" | "stream" | "test"
  /** Null is the default device. */
  device: string | null
  stream: string
  /** The receive stream with this name, or null for the one at `stream`. */
  streamName: string | null
  /** `find_psk`, `find_rtty`, `find_tones`, or a catalog mode. */
  mode: string
  centerHz: number
  /** How hard to look in FT8 and FT4. */
  depth: Depth
  /** The periods to send in. */
  turn: Turn
  /** What FT8 and FT4 exchange in place of a report. */
  contest: Contest | null
  /** In the other modes the exchange is the one FathomLogger sends. */
  loggerExchange: boolean
  reverse: boolean
  running: boolean
  /** Null until the operator picks what feeds the radio. */
  output: Order["output"] | null
  /** Where decoded speech is played. Null until the operator picks one. */
  speaker: string | null
  /** What the operator speaks into for digital voice. Null until it is chosen. */
  microphone: string | null
  /** Keyed only when no station runs. Null is never. */
  rigctld: string | null
  maxTxS: number
  /** Name the mode with its RSID before a message, where it has one. */
  announce: boolean
  /** The power that WSPR messages name, in dBm. */
  powerDbm: number
  theme: string
  palette: string
  topHz: number
  /** Waterfall lines for each line heard. */
  speed: number
  /** Darkest level above the usual one, and decibels from dark to bright. */
  floorDb: number
  spanDb: number
  /** Where the waterfall begins. */
  lowHz: number
  /** What its lines tell apart. */
  detail: Detail
  /** Darker beside the signal that is read. */
  dim: boolean
  /** Soft edges between the bins. */
  smooth: boolean
  /** The waterfall's scale shows frequencies on the air when the dial is known. */
  airScale: boolean
  /** The stations of the logger's list are marked on the waterfall and the scope. */
  markers: boolean
  /** Seconds between the times on the waterfall, or 0. */
  guideS: number
  /** How far one step moves the chosen place, in hertz. */
  stepHz: number
  /** Longest recording, in minutes. */
  recordMin: number
  /** Record to small Opus files in place of WAV. */
  recordSmall: boolean
  /** Where received pictures and charts are saved by themselves, or null. */
  pictureFolder: string | null
  /** Give FT8 and FT4 messages and packet positions to the station, which passes them to the logger and the map. */
  share: boolean
  /** Go on listening after the window is closed. */
  keepOpen: boolean
  /** Show each new weather chart without its empty edges. */
  cropCharts: boolean
  /** The weather charts to tune the radio for, as `NMF 0233`. */
  faxPicks: string[]
  /** Show and tune the radio of this computer's station. */
  radio: boolean
  /** Change the mode when the dial comes to a place of the frequency plan. */
  followDial: boolean
  /** Read what another app follows, such as a satellite pass, in the mode it names. */
  followPass: boolean
  /** The scope of the band above the waterfall, its stream, its width in hertz or 0 for all, and whether it shades the places of all modes. */
  scope: boolean
  scopeName: string | null
  scopeSpanHz: number
  scopeAll: boolean
  /** When what changed at the station is shown over the waterfall. */
  events: EventShow
  /** What to go back to after it. */
  before: Before | null
  /** For the frequencies that differ. Empty shows those of all regions. */
  region: Region
  /** Clicks on the waterfall do not move the chosen place. */
  locked: boolean
  modem: string
  /** Stay connected to the modem for files. */
  files: boolean
  /** The KISS TNC for messages, and whether to stay connected to it. */
  tnc: string
  mail: boolean
  mailCall: string
  mailPath: string
  /** Winlink: my callsign, the way to a gateway, the gateway, and the TNC with its channel and digipeaters. */
  winlinkCall: string
  /** Other callsigns and tactical addresses to fetch for. */
  winlinkAlso: string
  winlinkWay: "internet" | "packet" | "modem"
  winlinkTo: string
  /** The station is no gateway. */
  winlinkPeer: boolean
  winlinkTnc: string
  winlinkPort: number
  winlinkVia: string
  /** The station map: how long ago heard, in minutes or 0 for all, and how it looks. */
  mapMinutes: number
  mapProjection: string
  units: Units
  /** Mark the station that is picked in another Fathom app. */
  followPicks: boolean
}

/** A signal that is followed, and what was set before it. */
export type Before = { id: string; set: string; mode: string; running: boolean }

export const DEFAULTS: Settings = {
  own: {}, sounds: {}, gainDb: 0, secondDial: false,
  source: "device", device: null, stream: "127.0.0.1:7312", streamName: null, mode: "find_psk", centerHz: 1000, depth: "normal", turn: "next", contest: null, loggerExchange: false, reverse: false, running: false,
  output: null, speaker: null, microphone: null, rigctld: null, maxTxS: 60, powerDbm: 37,
  theme: "system", palette: "ocean", topHz: 3000, speed: 1, floorDb: 0, spanDb: 60, smooth: false, lowHz: 0, detail: "usual", dim: false, airScale: false, markers: true, guideS: 0, stepHz: 1,
  pictureFolder: null,
  recordMin: 60, recordSmall: false, announce: false, share: false, keepOpen: false, cropCharts: false, faxPicks: [], radio: false, followDial: false, followPass: false, events: "off", scope: false, scopeName: null, scopeSpanHz: 0, scopeAll: false, before: null, region: "", locked: false, modem: "127.0.0.1:8303", files: false,
  tnc: "127.0.0.1:8302", mail: false, mailCall: "", mailPath: "WIDE1-1",
  winlinkCall: "", winlinkAlso: "", winlinkWay: "internet", winlinkTo: "", winlinkPeer: false, winlinkTnc: "127.0.0.1:8000", winlinkPort: 0, winlinkVia: "",
  mapMinutes: 60, mapProjection: "mercator", units: "metric", followPicks: false,
}

/** JS8 at each of its speeds: id, name, length of a period and width. */
const JS8: [string, string, number, number][] = [["js8-slow", "JS8 slow", 30000, 25], ["js8-normal", "JS8 normal", 15000, 50], ["js8-fast", "JS8 fast", 10000, 80], ["js8-turbo", "JS8 turbo", 6000, 160]]

/** JT65, JT9 and JT4 with each of their spacings: id, name, and width from the spacing, the tones and the length of a tone. */
const JT: [string, string, number][] = [
  ...[1, 2, 4].map((n, i): [string, string, number] => [`jt65-${"abc"[i]}`, `JT65${"ABC"[i]}`, (65 * n + 1) * (11025 / 4096)]),
  ...[1, 2, 4, 8, 16, 32, 64, 128].map((n, i): [string, string, number] => [`jt9-${"abcdefgh"[i]}`, `JT9${"ABCDEFGH"[i]}`, (8 * n + 1) * (12000 / 6912)]),
  ...[1, 2, 4, 9, 18, 36, 72].map((n, i): [string, string, number] => [`jt4-${"abcdefg"[i]}`, `JT4${"ABCDEFG"[i]}`, (3 * n + 1) * (11025 / 2520)]),
]

/** The modes the receiver has, by family. */
export const MODES: { label: string; modes: { id: string; name: string }[] }[] = [
  { label: "Decode every signal", modes: [{ id: "find_psk", name: "Find PSK" }, { id: "find_rtty", name: "Find RTTY" }, { id: "find_tones", name: "Find DominoEX, THOR and MFSK" }] },
  {
    label: "Decode one signal",
    modes: [["psk31", "PSK31"], ["psk63", "PSK63"], ["psk125", "PSK125"], ["psk250", "PSK250"], ["psk500", "PSK500"],
      ["qpsk31", "QPSK31"], ["qpsk63", "QPSK63"], ["qpsk125", "QPSK125"], ["qpsk250", "QPSK250"], ["qpsk500", "QPSK500"],
      ["rtty-45", "RTTY 45"], ["rtty-50", "RTTY 50"], ["rtty-75", "RTTY 75"],
      ...["DominoEX", "THOR"].flatMap((name) => [4, 5, 8, 11, 16, 22].map((n) => [`${name.toLowerCase()}-${n}`, `${name} ${n}`])),
      ...[4, 8, 11, 16, 22, 31, 32, 64].map((n) => [`mfsk${n}`, `MFSK${n}`]),
      ...["Olivia", "Contestia"].flatMap((name) => ["4/125", "4/250", "8/250", "8/500", "16/500", "16/1000", "32/1000"].map((size) => [`${name.toLowerCase()}-${size.replace("/", "-")}`, `${name} ${size}`])),
      ...[500, 1000, 2000].flatMap((width) => ["short", "long"].map((kind) => [`mt63-${width}-${kind}`, `MT63 ${width} ${kind}`])),
      ["hell", "Feld-Hell"], ["hell-smt", "S/MT-Hell"], ["hell-cmt", "C/MT-Hell"]].map(([id, name]) => ({ id: id!, name: name! })),
  },
  { label: "Timed modes (need a correct clock)", modes: [{ id: "ft8", name: "FT8" }, { id: "ft4", name: "FT4" }, ...JS8.map(([id, name]) => ({ id, name })), { id: "wspr", name: "WSPR" }, ...JT.map(([id, name]) => ({ id, name }))] },
  { label: "Packet and APRS", modes: [{ id: "packet-1200", name: "Packet 1200" }, { id: "packet-300", name: "Packet 300 (HF)" }, { id: "packet-9600", name: "Packet 9600" }, { id: "packet-19200", name: "Packet 19200" }] },
  { label: "Satellite packet", modes: [["bpsk-1200", "BPSK 1200"], ["bpsk-2400", "BPSK 2400"], ["fsk-1200", "FSK 1200"], ["fsk-2400", "FSK 2400"], ["fsk-4800", "FSK 4800"]].map(([id, name]) => ({ id: id!, name: name! })) },
  { label: "Satellite telemetry", modes: [{ id: "funcube", name: "FUNcube" }, { id: "ax100", name: "AX.100" }, { id: "hades", name: "HADES (AMSAT-EA)" }] },
  { label: "Safety broadcasts", modes: [{ id: "navtex", name: "NAVTEX" }, { id: "sitor-b", name: "SITOR-B" }] },
  { label: "Paging", modes: [{ id: "pocsag", name: "POCSAG" }] },
  { label: "Automatic link (ALE)", modes: [{ id: "ale-2g", name: "ALE 2G" }] },
  { label: "Pictures", modes: [{ id: "sstv", name: "SSTV" }, { id: "hamdrm", name: "HamDRM (digital)" }, { id: "wefax", name: "Weather fax" }] },
  { label: "Digital voice", modes: [{ id: "freedv", name: "FreeDV" }] },
  { label: "Time signals", modes: [{ id: "wwv", name: "WWV and WWVH" }] },
]

/** What the waterfall tells apart best. */
export const DETAILS: { id: Detail; name: string }[] = [
  { id: "time", name: "Fast changes, 12 Hz wide" },
  { id: "usual", name: "Balanced, 3 Hz wide" },
  { id: "frequency", name: "Close signals, 1 Hz wide" },
]

export const DEPTHS: { id: Depth; name: string }[] = [
  { id: "fast", name: "Fast, for a slow computer" }, { id: "normal", name: "Normal" }, { id: "deep", name: "Deep, for the weakest FT8" },
]

export const CONTESTS: { id: Contest; name: string }[] = [
  { id: "grid", name: "Grid contest" }, { id: "field_day", name: "Field Day" }, { id: "roundup", name: "Roundup" }, { id: "eu_vhf", name: "European VHF" },
]

/** Darkest and span choices for the waterfall, in decibels. */
export const FLOORS_DB = [-10, -5, 0, 5, 10, 15, 20]
export const SPANS_DB = [20, 30, 45, 60, 80]
export const STEPS_HZ = [1, 10, 100]

const KEY = "fathom.digital.settings"
const LOCAL = /^(127\.0\.0\.1|localhost|\[::1\]):\d{1,5}$/

export const isLocal = (addr: string) => LOCAL.test(addr) && Number(addr.split(":").at(-1)) < 65536

/** How long a recording can be allowed to get, in minutes. */
export const RECORD_MIN = [10, 30, 60, 240, 720]

/** `2026-12-23T20:09:15.123Z` as `20261223T200915Z`. */
const stamp = (now: number) => new Date(now).toISOString().replace(/[-:]|\.\d+/g, "")
/** What is saved of the decoded text. A message has its own title. */
export const textName = (now: number, title?: string) => `${title ? title.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 40) : "digital"}-${stamp(now)}.txt`

/** `digital-20261223T200915Z.wav`, or `.opus`: the file keeps its exact time itself. */
export const recordingName = (now: number, small = false) => `digital-${stamp(now)}.${small ? "opus" : "wav"}`

/** `1:02:03`, or `2:03`. */
export function clockText(seconds: number): string {
  const s = Math.floor(seconds)
  const two = (n: number) => String(n).padStart(2, "0")
  return s >= 3600 ? `${Math.floor(s / 3600)}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}` : `${Math.floor(s / 60)}:${two(s % 60)}`
}

export const fileName = (path: string) => path.split(/[\\/]/).at(-1) ?? path

/** What a WSPR message can name. */
export const POWERS_DBM = [0, 3, 7, 10, 13, 17, 20, 23, 27, 30, 33, 37, 40, 43, 47, 50, 53, 57, 60]
export const MAX_TX_S = [30, 60, 120, 300, 600]

function outputOf(v: unknown): Settings["output"] {
  if (!v || typeof v !== "object" || !("kind" in v)) return null
  if (v.kind === "default") return { kind: "default" }
  return v.kind === "device" && "name" in v && typeof v.name === "string" ? { kind: "device", name: v.name } : null
}

const isMode = (id: unknown) => MODES.some((f) => f.modes.some((m) => m.id === id))

function beforeOf(v: unknown): Before | null {
  const b = (v && typeof v === "object" ? v : {}) as Partial<Before>
  return typeof b.id === "string" && isMode(b.set) && isMode(b.mode) ? { id: b.id, set: b.set!, mode: b.mode!, running: b.running === true } : null
}

export const modeName = (id: string) => MODES.flatMap((f) => f.modes).find((m) => m.id === id)?.name ?? null

/**
 * What changes when another app follows a signal, or when that is over. A mode
 * that the operator chose meanwhile stays, and so does a receiver they stopped.
 */
export function passChange(s: Settings, wanted: { id: string; mode: string } | null): Partial<Settings> | null {
  if (s.before && (!s.followPass || wanted?.id !== s.before.id)) {
    const back = s.mode === s.before.set
    return { before: null, ...back && { mode: s.before.mode, running: s.running && s.before.running } }
  }
  if (!wanted || s.before || !s.followPass || s.source === "test" || !isMode(wanted.mode)) return null
  return { mode: wanted.mode, running: true, before: { id: wanted.id, set: wanted.mode, mode: s.mode, running: s.running } }
}

/** What the gain can be, in decibels. */
export const GAIN_DB = 40

const soundFrom = (v: Partial<Record<keyof Sound, unknown>>): Sound => ({
  source: v.source === "stream" || v.source === "test" ? v.source : "device",
  device: typeof v.device === "string" ? v.device : null,
  streamName: typeof v.streamName === "string" && v.streamName ? v.streamName.slice(0, 32) : null,
  output: outputOf(v.output),
  gainDb: typeof v.gainDb === "number" && Math.abs(v.gainDb) <= GAIN_DB ? Math.round(v.gainDb) : 0,
  secondDial: v.secondDial === true,
})

export function parseSettings(raw: string | null): Settings {
  let v: Partial<Record<keyof Settings, unknown>> = {}
  try {
    const read: unknown = JSON.parse(raw ?? "{}")
    if (read && typeof read === "object") v = read
  } catch { /* unreadable settings are the defaults */ }
  const text = (key: "theme" | "palette" | "mailCall" | "mailPath" | "mapProjection" | "winlinkCall" | "winlinkAlso" | "winlinkTo" | "winlinkVia", other: string) => (typeof v[key] === "string" ? (v[key] as string).slice(0, 64) : other)
  const among = (key: "speed" | "lowHz" | "guideS" | "stepHz" | "mapMinutes", all: number[]) => (all.includes(v[key] as number) ? (v[key] as number) : DEFAULTS[key])
  const addr = (key: "stream" | "modem" | "tnc" | "winlinkTnc") => (typeof v[key] === "string" && isLocal(v[key] as string) ? (v[key] as string) : DEFAULTS[key])
  /** What modes share or keep for themselves. */
  const ownOf = (o: Partial<Record<keyof Own, unknown>>): Own => ({
    centerHz: typeof o.centerHz === "number" && o.centerHz >= 100 && o.centerHz <= 3900 ? o.centerHz : DEFAULTS.centerHz,
    reverse: o.reverse === true,
    topHz: TOPS_HZ.includes(o.topHz as number) ? (o.topHz as number) : DEFAULTS.topHz,
    floorDb: FLOORS_DB.includes(o.floorDb as number) ? (o.floorDb as number) : DEFAULTS.floorDb,
    spanDb: SPANS_DB.includes(o.spanDb as number) ? (o.spanDb as number) : DEFAULTS.spanDb,
  })
  const own = Object.entries(v.own && typeof v.own === "object" ? v.own : {}).filter(([id, o]) => isMode(id) && o && typeof o === "object")
  const sounds = Object.entries(v.sounds && typeof v.sounds === "object" ? v.sounds : {}).filter(([id, o]) => (id === SHARED || isMode(id)) && o && typeof o === "object")
  return {
    ...ownOf(v),
    ...soundFrom(v),
    sounds: Object.fromEntries(sounds.map(([id, o]) => [id, soundFrom(o)])),
    own: Object.fromEntries(own.map(([id, o]) => [id, ownOf(o)])),
    stream: addr("stream"),
    mode: isMode(v.mode) ? (v.mode as string) : DEFAULTS.mode,
    depth: DEPTHS.some((d) => d.id === v.depth) ? (v.depth as Depth) : DEFAULTS.depth,
    loggerExchange: v.loggerExchange === true,
    contest: CONTESTS.some((c) => c.id === v.contest) ? (v.contest as Contest) : null,
    turn: v.turn === "even" || v.turn === "odd" ? v.turn : "next",
    running: v.running === true,
    rigctld: typeof v.rigctld === "string" && isLocal(v.rigctld) ? v.rigctld : null,
    speaker: typeof v.speaker === "string" && v.speaker ? v.speaker : null,
    microphone: typeof v.microphone === "string" && v.microphone ? v.microphone : null,
    maxTxS: MAX_TX_S.includes(v.maxTxS as number) ? (v.maxTxS as number) : DEFAULTS.maxTxS,
    powerDbm: POWERS_DBM.includes(v.powerDbm as number) ? (v.powerDbm as number) : DEFAULTS.powerDbm,
    theme: text("theme", DEFAULTS.theme),
    palette: text("palette", DEFAULTS.palette),
    speed: among("speed", SPEEDS),
    smooth: v.smooth === true,
    lowHz: among("lowHz", LOWS_HZ),
    detail: DETAILS.some((d) => d.id === v.detail) ? (v.detail as Detail) : DEFAULTS.detail,
    dim: v.dim === true,
    airScale: v.airScale === true,
    markers: v.markers !== false,
    guideS: among("guideS", GUIDES_S),
    stepHz: among("stepHz", STEPS_HZ),
    recordSmall: v.recordSmall === true,
    announce: v.announce === true,
    recordMin: RECORD_MIN.includes(v.recordMin as number) ? (v.recordMin as number) : DEFAULTS.recordMin,
    pictureFolder: typeof v.pictureFolder === "string" && v.pictureFolder ? v.pictureFolder : null,
    share: v.share === true,
    keepOpen: v.keepOpen === true,
    cropCharts: v.cropCharts === true,
    faxPicks: Array.isArray(v.faxPicks) ? [...new Set(v.faxPicks)].filter(isChart) : [],
    radio: v.radio === true,
    followDial: v.followDial === true,
    followPass: v.followPass === true,
    events: typeof v.events === "string" && Object.hasOwn(EVENT_SHOWS, v.events) ? (v.events as EventShow) : "off",
    scope: v.scope === true,
    scopeName: typeof v.scopeName === "string" && v.scopeName ? v.scopeName : null,
    scopeSpanHz: SPANS_HZ.includes(v.scopeSpanHz as number) ? (v.scopeSpanHz as number) : 0,
    scopeAll: v.scopeAll === true,
    before: beforeOf(v.before),
    region: typeof v.region === "string" && v.region in REGIONS ? (v.region as Region) : "",
    locked: v.locked === true,
    modem: addr("modem"),
    files: v.files === true,
    tnc: addr("tnc"),
    mail: v.mail === true,
    mailCall: text("mailCall", ""),
    mailPath: text("mailPath", DEFAULTS.mailPath),
    winlinkCall: text("winlinkCall", ""),
    winlinkAlso: text("winlinkAlso", ""),
    winlinkWay: v.winlinkWay === "packet" || v.winlinkWay === "modem" ? v.winlinkWay : "internet",
    winlinkTo: text("winlinkTo", ""),
    winlinkPeer: v.winlinkPeer === true,
    winlinkTnc: addr("winlinkTnc"),
    winlinkPort: Number.isInteger(v.winlinkPort) && (v.winlinkPort as number) >= 0 && (v.winlinkPort as number) < 16 ? (v.winlinkPort as number) : 0,
    winlinkVia: text("winlinkVia", ""),
    mapMinutes: among("mapMinutes", AGES_MIN),
    mapProjection: text("mapProjection", DEFAULTS.mapProjection),
    units: v.units === "imperial" ? "imperial" : "metric",
    followPicks: v.followPicks === true,
  }
}

export const readSettings = () => parseSettings(localStorage.getItem(KEY))
export const saveSettings = (settings: Settings) => localStorage.setItem(KEY, JSON.stringify(settings))

export function sourceOf(s: Settings): Source {
  if (s.source === "test") return { kind: "test" }
  if (s.source === "stream" && s.streamName !== null) return { kind: "named", name: s.streamName }
  // `localhost` is for people. The receiver wants an address.
  if (s.source === "stream") return { kind: "stream", addr: s.stream.replace("localhost", "127.0.0.1") }
  return { kind: "device", name: s.device }
}

export const isOne = (mode: string) => MODES[1]!.modes.some((m) => m.id === mode)

/** Received only. Nothing here can send them. */
export const isBroadcast = (mode: string) => MODES.find((f) => f.label === "Safety broadcasts")!.modes.some((m) => m.id === mode)

const PACKET = ["Packet and APRS", "Satellite packet"].flatMap((label) => MODES.find((f) => f.label === label)!.modes.map((m) => m.id))
export const isPacket = (mode: string) => PACKET.includes(mode)

/** BPSK has a carrier in the audio, at this place unless another is chosen, and is so wide. */
const BPSK: Record<string, { centerHz: number; widthHz: number }> = { "bpsk-1200": { centerHz: 1500, widthHz: 2100 }, "bpsk-2400": { centerHz: 1800, widthHz: 4200 } }
export const isBpsk = (mode: string) => mode in BPSK

/** The width of a signal in the modes with a known one. */
export const widthOf = (mode: string) => PERIOD[mode]?.widthHz ?? BPSK[mode]?.widthHz

/** MT63 begins at 500 Hz unless another place is chosen, and all of it has to fit in the audio. */
const mt63Width = (mode: string) => (mode.startsWith("mt63-") ? Number(mode.split("-")[1]) : 0)
const placeOf = (s: Settings) => Math.max(s.centerHz, mt63Width(s.mode) / 2 + 50, isPeriods(s.mode) && !isFt(s.mode) ? Math.ceil(PERIOD[s.mode]!.widthHz / 2 + 100) : 0)

/** What changes with the mode: broadcasts and some others have a usual place. */
export const modeChange = (mode: string): Partial<Settings> => (isBroadcast(mode) ? { mode, centerHz: 1700 } : mode === "wspr" ? { mode, centerHz: 1500 } : isBpsk(mode) ? { mode, centerHz: BPSK[mode]!.centerHz } : mt63Width(mode) ? { mode, centerHz: 500 + mt63Width(mode) / 2 } : { mode })

/**
 * `next` on top of `old`. Another mode comes with what it had last time, except
 * for what `next` says.
 */
export function changed(old: Settings, next: Partial<Settings>): Settings {
  if (next.mode === undefined || next.mode === old.mode) return { ...old, ...next }
  const kept = Object.fromEntries(OWN.map((key) => [key, old[key]])) as Own
  const sounds = { ...old.sounds, [hasOwnSound(old) ? old.mode : SHARED]: soundOf(old) }
  const sound = sounds[next.mode] ?? sounds[SHARED] ?? soundOf(old)
  const now = { ...old, ...modeChange(next.mode), ...old.own[next.mode], ...sound, ...next, sounds, own: { ...old.own, [old.mode]: kept } }
  // Only some modes go as far up as others.
  return { ...now, topHz: Math.min(now.topHz, Math.max(...topsOf(next.mode))) }
}

/** The mode in use does not share its sound with the others. */
export const hasOwnSound = (s: Settings) => s.mode in s.sounds

/** Give the mode in use its own sound, beginning with what it has, or the shared one again. */
export function ownSound(s: Settings, own: boolean): Partial<Settings> {
  if (own === hasOwnSound(s)) return {}
  if (own) return { sounds: { ...s.sounds, [SHARED]: soundOf(s), [s.mode]: soundOf(s) } }
  const { [s.mode]: _, ...sounds } = s.sounds
  return { ...sounds[SHARED], sounds }
}

/** What to change to read what was announced. Only some modes are read at a chosen place. */
export const taking = ({ mode, centerHz, reverse }: Offer): Partial<Settings> => ({ mode, reverse, ...(isOne(mode) || isBroadcast(mode) || isPeriods(mode) || mode in HELL ? { centerHz } : {}) })

/** The reading of `s`, from the start of what was announced when that is what it reads. */
export function readingSince(reading: Reading, offer: Offer | null): Reading {
  const same = offer && reading.kind === "one" && reading.mode === offer.mode && reading.center_hz === offer.centerHz && reading.reverse === offer.reverse
  return same ? { ...reading, since_ms: offer.sinceMs } : reading
}

export const isPeriods = (mode: string) => MODES[2]!.modes.some((m) => m.id === mode)

/** Pictures from person to person, which have their own panel. */
export const isPictures = (mode: string) => mode === "sstv" || mode === "hamdrm"

/** The modes that have contests, and whose messages are given to the station. */
export const isFt = (mode: string) => mode === "ft8" || mode === "ft4"

/** Messages of JS8 may take several periods, one after the other, and have no turns. */
export const isJs8 = (mode: string) => mode.startsWith("js8-")

/** How long a period takes, and how wide a signal is. */
export const PERIOD: Record<string, { ms: number; widthHz: number }> = { ft8: { ms: 15000, widthHz: 50 }, ft4: { ms: 7500, widthHz: 4 * (12000 / 576) }, wspr: { ms: 120000, widthHz: 4 * (12000 / 8192) }, ...Object.fromEntries(JS8.map(([id, , ms, widthHz]) => [id, { ms, widthHz }])), ...Object.fromEntries(JT.map(([id, , widthHz]) => [id, { ms: 60000, widthHz }])) }

/** The periods the station does not send in that was heard at `atMs`. */
export const otherTurn = (mode: string, atMs: number): Turn => (Math.floor(atMs / PERIOD[mode]!.ms) % 2 ? "even" : "odd")

/** Farthest that the periods can be moved from this computer's clock, in milliseconds. */
export const MAX_CLOCK_MS = 7000

/** Even or odd, and how much of the period has passed. `clockMs` is what this computer's clock lacks. */
export function periodAt(mode: string, now: number, clockMs: number): { turn: "even" | "odd"; part: number; secondsLeft: number } {
  const { ms } = PERIOD[mode]!
  const number = Math.floor((now + clockMs) / ms)
  const into = now + clockMs - number * ms
  return { turn: number % 2 ? "odd" : "even", part: into / ms, secondsLeft: Math.ceil((ms - into) / 1000) }
}

/** The newest wish about a weather chart. */
export type FaxOrder = { order: number; start: { ioc: number; lpm: number } | null }
export const NO_ORDER: FaxOrder = { order: 0, start: null }

/** `clockMs` is not kept: a clock is set sooner or later. `other` is the station the operator is answering. */
export function readingOf(s: Settings, clockMs = 0, dialHz: number | null = null, fax: FaxOrder = NO_ORDER, other: string | null = null): Reading {
  if (s.mode === "find_psk" || s.mode === "find_rtty") return { kind: s.mode }
  if (s.mode === "find_tones") return { kind: s.mode, reverse: s.reverse }
  if (isPeriods(s.mode)) return { kind: "periods", mode: s.mode, depth: s.depth, clock_ms: clockMs, focus_hz: s.centerHz - PERIOD[s.mode]!.widthHz / 2, top_hz: s.topHz > 4000 ? s.topHz : null, expect: { other, contest: s.contest } }
  if (isBroadcast(s.mode)) return { kind: "broadcast", mode: s.mode, center_hz: Math.min(3800, Math.max(200, s.centerHz)), reverse: s.reverse }
  if (s.mode === "pocsag") return { kind: "pages" }
  if (s.mode === "ale-2g") return { kind: "calls" }
  if (s.mode === "funcube") return { kind: "telemetry" }
  if (s.mode === "ax100") return { kind: "frames" }
  if (s.mode === "hades") return { kind: "hades" }
  if (s.mode === "sstv") return { kind: "pictures" }
  if (s.mode === "hamdrm") return { kind: "hamdrm" }
  if (s.mode in HELL) return { kind: "letters", mode: s.mode, center_hz: Math.min(3800, Math.max(200, s.centerHz)) }
  if (s.mode === "wefax") return { kind: "fax", ...fax }
  if (s.mode === "freedv") return { kind: "voice", speaker: s.speaker, radio: s.output }
  if (s.mode === "wwv") return { kind: "time", dial_hz: dialHz }
  if (isPacket(s.mode)) return { kind: "packet", mode: s.mode, center_hz: isBpsk(s.mode) ? s.centerHz : null }
  return { kind: "one", mode: s.mode, center_hz: placeOf(s), shift_hz: null, reverse: s.reverse }
}

/** The radio always sends on its first dial. */
const ON_SECOND = "This mode listens on VFO B, and the radio transmits on the main VFO"

/** The power that was typed, 1 to 100 percent, or null. */
export function percentOf(text: string): number | null {
  const n = /^\s*\d{1,3}\s*%?\s*$/.test(text) ? parseInt(text) : 0
  return n >= 1 && n <= 100 ? n : null
}

/** Why Send is off, or null when it is on. */
export function whyNotSend(s: Settings, text: string): string | null {
  if (isBroadcast(s.mode)) return "Safety broadcasts are receive only"
  if (s.mode === "pocsag") return "Paging is receive only"
  if (s.mode === "funcube" || s.mode === "ax100" || s.mode === "hades") return "Telemetry is receive only"
  if (s.mode === "ale-2g") return "ALE is receive only"
  if (s.mode === "freedv") return "FreeDV transmits speech. Press Talk"
  if (s.mode === "wwv") return "Time signals are receive only"
  if (s.mode === "wefax") return "Weather charts are receive only"
  if (isPictures(s.mode)) return "To transmit a picture, press Send a picture"
  if (isPacket(s.mode)) return "Packet is receive only here. To send messages, open Mail"
  if (!isOne(s.mode) && !isPeriods(s.mode)) return "Choose one mode, or click a signal first"
  if (s.running && s.source === "test") return "Test signals are on, so transmitting is off"
  if (s.secondDial) return ON_SECOND
  if (!s.output) return "Choose a transmit audio output in Settings, under Audio"
  if (s.mode === "wspr" && s.maxTxS < 120) return "WSPR takes 111 s. Set the time limit in Settings, under Radio, to 2 minutes"
  if (s.mode === "wspr" && !(s.centerHz >= 1400 && s.centerHz <= 1600)) return "WSPR transmits between 1400 and 1600 Hz"
  return text.trim() ? null : "Write a message first"
}

/** What to say about a text that does not name this station, or null. Sending it is still possible: not every over needs the callsign. */
export function unnamed(text: string, mycall: string | undefined): string | null {
  if (!text.trim()) return null
  const own = mycall?.trim().toUpperCase()
  if (!own) return "Your callsign is not set. Enter it in Settings, under Station"
  return text.toUpperCase().includes(own) ? null : "Your callsign is not in this text"
}

/** What a text of another app would be sent as. Its own text is put in later. */
export function readyFor(s: Settings, clockMs: number, playing: boolean): Ready {
  const why = playing ? "A recording is open, so transmitting is off" : s.mode === "wspr" ? "WSPR transmits only from this window" : whyNotSend(s, "text")
  const order = why ? null : orderOf(s, "text", clockMs)
  return order ? { as: order } : { not: why ?? "You cannot transmit now" }
}

/** Why a picture or a tone of so many seconds cannot be sent now, or null. */
export function whyNotPicture(s: Settings, seconds: number): string | null {
  if (s.running && s.source === "test") return "Test signals are on, so transmitting is off"
  if (s.secondDial) return ON_SECOND
  if (!s.output) return "Choose a transmit audio output in Settings, under Audio"
  return seconds > s.maxTxS ? `This takes ${Math.round(seconds)} s. The time limit in Settings is ${s.maxTxS} s` : null
}

/** Why Talk is off in digital voice, or null. */
export function whyNotTalk(s: Settings): string | null {
  const why = whyNotPicture(s, 0)
  return why ?? (s.microphone ? null : "Choose a microphone first")
}

/** What the operator says, until they are done or the time limit is reached. */
export const speechOrder = (s: Settings): Order | null =>
  whyNotTalk(s) || !s.output || !s.microphone ? null
    : { text: "", mode: "freedv", microphone: { kind: "device", name: s.microphone }, center_hz: 1500, reverse: false, turn: "next", clock_ms: 0, output: s.output, rigctld: s.rigctld?.replace("localhost", "127.0.0.1") ?? null, max_tx_s: s.maxTxS }

/** A picture with what is on it, or the tone for tuning. */
export const pictureOrder = (s: Settings, mode: string, text: string, picture?: string, parcel?: Parcel): Order | null =>
  s.output && { text, mode, ...(picture !== undefined && { picture }), ...(parcel && { parcel }), center_hz: 1900, reverse: false, turn: "next", clock_ms: 0, output: s.output, rigctld: s.rigctld?.replace("localhost", "127.0.0.1") ?? null, max_tx_s: s.maxTxS }

export const orderOf = (s: Settings, text: string, clockMs = 0): Order | null =>
  whyNotSend(s, text) || !s.output
    ? null
    : { text, mode: s.mode, center_hz: placeOf(s), reverse: s.reverse, turn: isJs8(s.mode) ? "next" : s.turn, clock_ms: isPeriods(s.mode) ? clockMs : 0, output: s.output, rigctld: s.rigctld?.replace("localhost", "127.0.0.1") ?? null, max_tx_s: s.maxTxS, ...(s.announce && !isPeriods(s.mode) && { announce: true }) }
