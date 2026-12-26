// How the operator likes the screen: theme, sizes, layout, alerts, filters.
// Everything here is cosmetic or a filter; decoder settings live in ui-settings.

import { THEMES, type ThemeName } from "@fathom/theme/names"

import { DEFAULT_REGION, readBookmarks, type Bookmark, type PlanRegion } from "./bandplan.ts"
import type { DupeRule, MultRule } from "./contest.ts"
import { DEFAULT_SQUELCH_DB } from "./squelch.ts"

export const PREFS_KEY = "fathom.prefs"

export type Theme = ThemeName
export type SpotsSide = "right" | "left"
export type PaneWidth = "narrow" | "normal" | "wide"
export type ClickAction = "tune" | "follow"
export type StartMode = "last" | "live" | "offline"
/** What draws the waterfall body: the GPU when it is fast enough (auto), always the GPU, or always the CPU. */
export type WaterfallRenderer = "auto" | "gpu" | "cpu"

export type Prefs = {
  theme: Theme
  /** Root text size, 0.85 to 1.4. */
  textScale: number
  /** Copy text size in px. */
  copyPx: number
  spotsSide: SpotsSide
  spotsWidth: PaneWidth
  showCopy: boolean
  showSpectrum: boolean
  /** Height of the spectrum strip above the waterfall, in CSS px. */
  spectrumPx: number
  /** Most waterfall frames per second. 0 matches the display's own refresh rate. */
  maxFps: number
  /** The operator picked the frame rate. Until then the desktop app caps it at DESKTOP_FPS. */
  maxFpsSet: boolean
  waterfallRenderer: WaterfallRenderer
  /** Live copy and labels show a channel only at or above this SNR, in dB. 0 shows every channel. */
  liveSquelchDb: number
  /** A single click on a trace, label or spot: tune the radio, or only follow it. Double-click always tunes. */
  click: ClickAction
  /** A double-click on a station tunes, or tunes and opens it in FathomLogger for review. */
  doubleClick: "tune" | "log"
  /** Mark the stations FathomLogger lists on the waterfall. */
  markers: boolean
  /** Follow the station that is picked in another Fathom app. */
  followPicks: boolean
  /** Speed and strength on the waterfall's own labels. */
  labelDetail: boolean
  /** How much each frequency was in use, under the waterfall. */
  occupancy: boolean
  /** A small waterfall for each other band of a listener that copies several. */
  otherBands: boolean
  utcSeconds: boolean
  startMode: StartMode
  /** Start the input as soon as FathomCW opens in Live. */
  autoStart: boolean
  lastMode: "live" | "offline" | null
  watchList: string
  alertSound: boolean
  alertNotify: boolean
  cqOnly: boolean
  minSnrDb: number
  wpmMin: number
  /** 0 means no upper limit. */
  wpmMax: number
  bandMemory: Record<string, number>
  /** Faint lines for CW segment ends, QRP, FT8, and beacons on the waterfall. */
  bandPlan: boolean
  /** Also mark the US Extra / General CW edges. */
  usEdges: boolean
  /** Whose band plan sets the CW segment ends. */
  planRegion: PlanRegion
  /** Hide stations and spots outside the CW segment (telnet and PSK Reporter included). */
  cwOnly: boolean
  bookmarks: Bookmark[]
  /** How multipliers count: none, DXCC per band, zone per band, CQWW (both), WPX prefix. */
  contestMults: MultRule
  contestDupes: DupeRule
  /** Listen for a logger's UDP contact broadcasts (desktop app). Off unless turned on. */
  contactLogListen: boolean
  contactLogAddress: string
}

/** Frame-rate caps offered. 0 matches the display; a cap above the display's rate acts the same. */
export const FPS_CHOICES = [0, 360, 240, 165, 144, 120, 60, 30, 20, 15, 10, 5]

/** The desktop app's frame cap until the operator picks one: the web view's drawing costs a core on older GPUs. */
export const DESKTOP_FPS = 30

/** Dragging the split above this hides the spectrum. */
export const SPECTRUM_MIN_PX = 32

export const DEFAULT_PREFS: Prefs = {
  /** Follow the desktop: Qt or GTK colours on Linux, light/dark everywhere. */
  theme: "system",
  textScale: 1,
  copyPx: 14,
  spotsSide: "right",
  spotsWidth: "normal",
  showCopy: true,
  showSpectrum: true,
  spectrumPx: 64,
  maxFps: 0,
  maxFpsSet: false,
  waterfallRenderer: "auto",
  liveSquelchDb: DEFAULT_SQUELCH_DB,
  click: "follow",
  doubleClick: "tune",
  markers: true,
  followPicks: false,
  labelDetail: false,
  occupancy: true,
  otherBands: true,
  utcSeconds: false,
  startMode: "last",
  autoStart: false,
  lastMode: null,
  watchList: "",
  alertSound: true,
  alertNotify: false,
  cqOnly: false,
  minSnrDb: 0,
  wpmMin: 0,
  wpmMax: 0,
  bandMemory: {},
  bandPlan: true,
  usEdges: false,
  planRegion: DEFAULT_REGION,
  cwOnly: false,
  bookmarks: [],
  contestMults: "none",
  contestDupes: "band",
  contactLogListen: false,
  contactLogAddress: "127.0.0.1:12060",
}

const pick = <T extends string>(value: unknown, allowed: readonly T[], fallback: T): T =>
  allowed.includes(value as T) ? (value as T) : fallback
const num = (value: unknown, low: number, high: number, fallback: number) =>
  typeof value === "number" && Number.isFinite(value) ? Math.min(high, Math.max(low, value)) : fallback
const bool = (value: unknown, fallback: boolean) => (typeof value === "boolean" ? value : fallback)

/** Anything unreadable or out of range falls back to the default for that one field. */
export function readPrefs(raw: string | null, desktop = false): Prefs {
  let parsed: Record<string, unknown> = {}
  try {
    const value = raw ? (JSON.parse(raw) as unknown) : {}
    if (value && typeof value === "object" && !Array.isArray(value)) parsed = value as Record<string, unknown>
  } catch {
    parsed = {}
  }
  const d = DEFAULT_PREFS
  const savedFps = FPS_CHOICES.includes(Number(parsed.maxFps)) ? Number(parsed.maxFps) : d.maxFps
  // A rate saved before the operator could be asked counts only if it is not the old default.
  const maxFpsSet = bool(parsed.maxFpsSet, parsed.maxFps !== undefined && savedFps !== 0)
  const memory: Record<string, number> = {}
  if (parsed.bandMemory && typeof parsed.bandMemory === "object") {
    for (const [band, khz] of Object.entries(parsed.bandMemory as Record<string, unknown>)) {
      if (typeof khz === "number" && Number.isFinite(khz) && khz > 0) memory[band] = khz
    }
  }
  return {
    theme: pick(parsed.theme, THEMES, d.theme),
    textScale: num(parsed.textScale, 0.85, 1.4, d.textScale),
    copyPx: num(parsed.copyPx, 11, 24, d.copyPx),
    spotsSide: pick(parsed.spotsSide, ["right", "left"] as const, d.spotsSide),
    spotsWidth: pick(parsed.spotsWidth, ["narrow", "normal", "wide"] as const, d.spotsWidth),
    showCopy: bool(parsed.showCopy, d.showCopy),
    showSpectrum: bool(parsed.showSpectrum, d.showSpectrum),
    spectrumPx: Math.round(num(parsed.spectrumPx, SPECTRUM_MIN_PX, 480, d.spectrumPx)),
    maxFps: maxFpsSet ? savedFps : desktop ? DESKTOP_FPS : d.maxFps,
    maxFpsSet,
    waterfallRenderer: pick(parsed.waterfallRenderer, ["auto", "gpu", "cpu"] as const, d.waterfallRenderer),
    liveSquelchDb: num(parsed.liveSquelchDb, 0, 30, d.liveSquelchDb),
    click: pick(parsed.click, ["tune", "follow"] as const, d.click),
    utcSeconds: bool(parsed.utcSeconds, d.utcSeconds),
    startMode: pick(parsed.startMode, ["last", "live", "offline"] as const, d.startMode),
    autoStart: bool(parsed.autoStart, d.autoStart),
    lastMode: parsed.lastMode === "live" || parsed.lastMode === "offline" ? parsed.lastMode : null,
    watchList: typeof parsed.watchList === "string" ? parsed.watchList.slice(0, 4000) : d.watchList,
    alertSound: bool(parsed.alertSound, d.alertSound),
    alertNotify: bool(parsed.alertNotify, d.alertNotify),
    cqOnly: bool(parsed.cqOnly, d.cqOnly),
    minSnrDb: num(parsed.minSnrDb, 0, 60, d.minSnrDb),
    wpmMin: num(parsed.wpmMin, 0, 80, d.wpmMin),
    wpmMax: num(parsed.wpmMax, 0, 80, d.wpmMax),
    bandMemory: memory,
    bandPlan: bool(parsed.bandPlan, d.bandPlan),
    doubleClick: pick(parsed.doubleClick, ["tune", "log"] as const, d.doubleClick),
    markers: bool(parsed.markers, d.markers),
    followPicks: bool(parsed.followPicks, d.followPicks),
    labelDetail: bool(parsed.labelDetail, d.labelDetail),
    occupancy: bool(parsed.occupancy, d.occupancy),
    otherBands: bool(parsed.otherBands, d.otherBands),
    usEdges: bool(parsed.usEdges, d.usEdges),
    planRegion: pick(parsed.planRegion, ["r1", "r2", "r3", "contest"] as const, d.planRegion),
    cwOnly: bool(parsed.cwOnly, d.cwOnly),
    bookmarks: readBookmarks(parsed.bookmarks),
    contestMults: pick(parsed.contestMults, ["none", "dxcc-band", "zone-band", "cqww", "wpx"] as const, d.contestMults),
    contestDupes: pick(parsed.contestDupes, ["band", "contest"] as const, d.contestDupes),
    contactLogListen: bool(parsed.contactLogListen, d.contactLogListen),
    contactLogAddress:
      typeof parsed.contactLogAddress === "string" && parsed.contactLogAddress.trim() ? parsed.contactLogAddress.trim().slice(0, 64) : d.contactLogAddress,
  }
}

export function writePrefs(prefs: Prefs): string {
  return JSON.stringify(prefs)
}

/** Which mode to open in. The desktop app is usually on a radio, so it starts live. */
export function startingMode(prefs: Prefs, desktop: boolean): "live" | "offline" {
  if (prefs.startMode === "live" || prefs.startMode === "offline") return prefs.startMode
  return prefs.lastMode ?? (desktop ? "live" : "offline")
}

export const SPOTS_WIDTH_PX: Record<PaneWidth, number> = { narrow: 300, normal: 400, wide: 520 }

// --- Backup ---------------------------------------------------------------

/**
 * Every saved setting is under this prefix. The listener API token is not
 * exported, and neither is the loaded cty.dat (a reference file, reload it).
 */
const PREFIX = "fathom."
// PSK Reporter stays off on a restored computer until turned on there.
const PRIVATE = new Set(["fathom.apiToken", "fathom.cty", "fathom.psk"])

export type Backup = { app: "fathom"; version: 1; savedAt: string; settings: Record<string, string> }

export function exportSettings(storage: Pick<Storage, "length" | "key" | "getItem">, now = new Date()): Backup {
  const settings: Record<string, string> = {}
  for (let n = 0; n < storage.length; n += 1) {
    const key = storage.key(n)
    if (!key || !key.startsWith(PREFIX) || PRIVATE.has(key)) continue
    const value = storage.getItem(key)
    if (value !== null) settings[key] = value
  }
  return { app: "fathom", version: 1, savedAt: now.toISOString(), settings }
}

/** Checks a backup file and returns the keys to write. Throws a readable error otherwise. */
export function readBackup(text: string): Record<string, string> {
  let parsed: unknown
  try {
    parsed = JSON.parse(text)
  } catch {
    throw new Error("That file is not a FathomCW settings backup (not JSON).")
  }
  const backup = parsed as Partial<Backup>
  if (!backup || backup.app !== "fathom" || typeof backup.settings !== "object" || backup.settings === null) {
    throw new Error("That file is not a FathomCW settings backup.")
  }
  const out: Record<string, string> = {}
  for (const [key, value] of Object.entries(backup.settings)) {
    if (key.startsWith(PREFIX) && !PRIVATE.has(key) && typeof value === "string") out[key] = value
  }
  if (Object.keys(out).length === 0) throw new Error("That backup holds no settings.")
  return out
}
