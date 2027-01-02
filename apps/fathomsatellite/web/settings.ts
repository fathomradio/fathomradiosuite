// What the page keeps between visits, on this device only.
import { readUnits, type Units } from "@fathom/ui/units"
import { isThemeName, type ThemeName } from "@fathom/theme/names"
import { checkPartner, MAX_PARTNERS, type Partner, type Pick } from "./partners.ts"
import { ANY, parseWish, type Wish } from "./transmitters.ts"
import { DEFAULT_PANELS, DEFAULT_ROWS, parsePanels, parseRows, type Panels, type Row } from "./layout.ts"
import { DEFAULT_LINES, MAX_TRACK, parseLines, type Lines } from "./lines.ts"
import { NO_CONVERTERS, parseStored, type Converters } from "./converter.ts"
import { DEFAULT_ANNOUNCE, parseAnnounce, type Announce } from "./announce.ts"

export interface Settings {
  grid: string
  heightM: number
  maskDeg: number
  hours: number
  minPeak: number
  favourites: number[]
  onlyFavourites: boolean
  /** What a satellite must offer to be searched. */
  wish: Wish
  /** What is between the antennas and the radio. */
  converters: Converters
  localTime: boolean
  units: Units
  theme: ThemeName
  /** How exact the operator says this computer's clock is, seconds. */
  clockS: number | null
  /** The downlink the operator listens to on each satellite, Hz, by catalog number. */
  downlinks: Record<string, number>
  /** Calendar reminders: minutes before, and the lowest peak that reminds. */
  remindMin: number
  remindPeak: number
  announce: Announce
  /** The operator's own call, to copy with the other details. */
  call: string
  partners: Partner[]
  /** Shortest shared time that counts, minutes. */
  minShared: number
  pick: Pick
  /** Stay with a satellite the operator chose after it sets. */
  stay: boolean
  /** How far below the horizon the sun must be to see a satellite, degrees. */
  twilight: number
  onlyByEye: boolean
  rows: Row[]
  panels: Panels
  lines: Lines
  /** Minutes of ground track before and after now. */
  trackBefore: number
  trackAfter: number
  /** Satellites kept on the map, up or not. */
  tracked: number[]
}

export const MAX_TRACKED = 50

export const DEFAULTS: Settings = {
  grid: "", heightM: 0, maskDeg: 0, hours: 24, minPeak: 10, favourites: [], onlyFavourites: false, wish: ANY, converters: NO_CONVERTERS, localTime: false, units: "metric", theme: "system", clockS: null,
  downlinks: {}, remindMin: 10, remindPeak: 30, announce: DEFAULT_ANNOUNCE,
  call: "", partners: [], minShared: 1, pick: "next", stay: false,
  twilight: 6, onlyByEye: false, rows: DEFAULT_ROWS, panels: DEFAULT_PANELS,
  lines: DEFAULT_LINES, trackBefore: 30, trackAfter: 100, tracked: [],
}

/** Downlinks a person may enter. */
export const MIN_HZ = 1e6
export const MAX_HZ = 100e9

const within = (v: unknown, low: number, high: number, other: number) =>
  typeof v === "number" && v >= low && v <= high ? v : other

/** Stored settings, with a default for anything missing or out of range. */
export function parseSettings(text: string | null): Settings {
  let v: Record<string, unknown> = {}
  try {
    const read: unknown = JSON.parse(text ?? "{}")
    if (read && typeof read === "object") v = read as Record<string, unknown>
  } catch { /* unreadable settings are the defaults */ }
  return {
    grid: typeof v.grid === "string" ? v.grid.slice(0, 8) : DEFAULTS.grid,
    heightM: within(v.heightM, -500, 10000, DEFAULTS.heightM),
    maskDeg: within(v.maskDeg, 0, 60, DEFAULTS.maskDeg),
    hours: within(v.hours, 1, 72, DEFAULTS.hours),
    minPeak: within(v.minPeak, 0, 90, DEFAULTS.minPeak),
    favourites: Array.isArray(v.favourites) ? v.favourites.filter(Number.isSafeInteger) : [],
    onlyFavourites: v.onlyFavourites === true,
    wish: parseWish(v.wish),
    converters: parseStored(v.converters),
    localTime: v.localTime === true,
    units: readUnits(v.units),
    theme: isThemeName(v.theme) ? v.theme : DEFAULTS.theme,
    clockS: typeof v.clockS === "number" && v.clockS >= 0 && v.clockS <= 60 ? v.clockS : null,
    downlinks: Object.fromEntries(Object.entries(v.downlinks && typeof v.downlinks === "object" ? v.downlinks : {})
      .filter(([id, hz]) => /^\d+$/.test(id) && typeof hz === "number" && hz >= MIN_HZ && hz <= MAX_HZ)) as Record<string, number>,
    remindMin: within(v.remindMin, 0, 120, DEFAULTS.remindMin),
    remindPeak: within(v.remindPeak, 0, 90, DEFAULTS.remindPeak),
    announce: parseAnnounce(v.announce),
    call: typeof v.call === "string" ? v.call.slice(0, 15) : "",
    partners: Array.isArray(v.partners) ? v.partners.flatMap(p => checkPartner(p) ?? []).slice(0, MAX_PARTNERS) : [],
    minShared: within(v.minShared, 0, 30, DEFAULTS.minShared),
    pick: v.pick === "first" || v.pick === "only" ? v.pick : "next",
    stay: v.stay === true,
    twilight: within(v.twilight, 0, 18, DEFAULTS.twilight),
    onlyByEye: v.onlyByEye === true,
    rows: parseRows(v.rows),
    panels: parsePanels(v.panels),
    lines: parseLines(v.lines),
    trackBefore: within(v.trackBefore, 0, MAX_TRACK, DEFAULTS.trackBefore),
    trackAfter: within(v.trackAfter, 0, MAX_TRACK, DEFAULTS.trackAfter),
    tracked: Array.isArray(v.tracked) ? v.tracked.filter(Number.isSafeInteger).slice(0, MAX_TRACKED) : [],
  }
}
