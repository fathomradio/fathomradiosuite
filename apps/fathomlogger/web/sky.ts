// Space weather and the aurora in words and on the map.

import type { MapViewProps } from "@fathom/map"
import { boxOutline } from "@fathom/map/projection"
import type { Aurora, Radar, SkyScales, SpaceWeather, Usable } from "./api.ts"

type PaintedRegion = NonNullable<MapViewProps["regions"]>[number]

export type SkyChoice = {
  weather: boolean
  aurora: boolean
  /** How strongly the aurora is drawn. 1 is the usual. */
  strength: number
  radar: boolean
  /** The highest usable frequency over 3000 km, or straight up. */
  usable: "" | "far" | "up"
  sun: boolean
  sunView: string
}
/** The wavelengths of the solar telescope, in ångströms. */
export const SUN_VIEWS = ["094", "131", "171", "195", "284", "304"]
export const STRENGTHS = { min: 0.25, max: 2, step: 0.25 }
export const SKY_EVERY_MS = 30 * 60_000

const KEY = "fathomlogger.sky"
const LAST = "fathomlogger.sky.last"
type Store = Pick<Storage, "getItem" | "setItem">
const read = (store: Store, key: string): Record<string, unknown> | null => {
  try {
    const v: unknown = JSON.parse(store.getItem(key) ?? "null")
    return typeof v === "object" && v !== null ? (v as Record<string, unknown>) : null
  } catch {
    return null
  }
}
/** All are off until the operator turns them on. */
export function readSky(store: Store = localStorage): SkyChoice {
  const v = read(store, KEY)
  return { weather: v?.weather === true, aurora: v?.aurora === true, strength: typeof v?.strength === "number" ? Math.min(STRENGTHS.max, Math.max(STRENGTHS.min, v.strength)) : 1, radar: v?.radar === true, usable: v?.usable === "far" || v?.usable === "up" ? v.usable : "", sun: v?.sun === true, sunView: SUN_VIEWS.find((s) => s === v?.sunView) ?? "195" }
}
export const saveSky = (choice: SkyChoice, store: Store = localStorage) => store.setItem(KEY, JSON.stringify(choice))

/** The last answer, for when there is no network. */
export function lastWeather(store: Store = localStorage): SpaceWeather | null {
  const v = read(store, LAST) as SpaceWeather | null
  return v && Number.isFinite(v.fetchedMs) && Array.isArray(v.kp) && Array.isArray(v.next) && Array.isArray(v.problems) ? v : null
}
export const keepWeather = (w: SpaceWeather, store: Store = localStorage) => store.setItem(LAST, JSON.stringify(w))

/** NOAA's names for steps 1 to 5 of its three scales. */
const STEPS = ["none", "minor", "moderate", "strong", "severe", "extreme"]
const KINDS = { g: "geomagnetic storm", r: "radio blackout", s: "radiation storm" } as const

/** `Minor radio blackout (R1), moderate geomagnetic storm (G2)`, or nothing when all is quiet. */
export function storms(of: SkyScales): string {
  const said = (["g", "r", "s"] as const).flatMap((k) => (of[k] ? [`${STEPS[of[k]]} ${KINDS[k]} (${k.toUpperCase()}${of[k]})`] : [])).join(", ")
  return said && said[0]!.toUpperCase() + said.slice(1)
}

/** An answer older than this says nothing about now. */
const NOW_MS = 6 * 3_600_000

/** NOAA counts a storm from Kp 5. */
export function warning(w: SpaceWeather, now: number): string {
  if (now - w.fetchedMs > NOW_MS) return ""
  const k = w.kp.at(-1)
  const high = k && k.kp >= 5 && now - Date.parse(k.from) <= NOW_MS + 3 * 3_600_000
  return (w.now && storms(w.now)) || (high ? "Geomagnetic storm" : "")
}

/** The parts of the line under the map, each with a value. */
export function skyFacts(w: SpaceWeather): [name: string, value: string][] {
  const k = w.kp.at(-1)
  const fact = (name: string, value: number | null): [string, string][] => (value === null ? [] : [[name, String(value)]])
  return [
    ...fact("Solar flux", w.flux), ...fact("Sunspots", w.sunspots), ...fact("A", w.aIndex),
    ...(k ? [["Kp", `${k.kp.toFixed(1)} at ${k.from.slice(11, 13)}–${String((Number(k.from.slice(11, 13)) + 3) % 24).padStart(2, "0")} UTC`] as [string, string]] : []),
  ]
}

/** What comes, when it is worth a word: `Forecast: 2026-12-25 minor geomagnetic storm (G1)`. */
export function outlook(w: SpaceWeather, now: number): string {
  const today = new Date(now).toISOString().slice(0, 10)
  const said = w.next.flatMap((s) => (s.day >= today && storms(s) ? [`${s.day} ${storms(s).toLowerCase().replace(/\((.)/g, (_, k: string) => `(${k.toUpperCase()}`)}`] : []))
  return said.length ? `Forecast: ${said.join("; ")}` : ""
}

export function ageText(fromMs: number, now: number): string {
  const m = Math.max(0, Math.round((now - fromMs) / 60_000))
  return m < 90 ? `${m} min ago` : m < 48 * 60 ? `${Math.round(m / 60)} h ago` : `${Math.round(m / 1440)} days ago`
}

/** Percent each level starts at, as the shell sends them, and its color. */
export const AURORA = [
  { from: 10, color: "#3fbf6b", opacity: 0.22 },
  { from: 30, color: "#7ddc3c", opacity: 0.34 },
  { from: 50, color: "#f0c419", opacity: 0.42 },
] as const
const band = (n: number) => (AURORA[n + 1] ? `${AURORA[n]!.from} to ${AURORA[n + 1]!.from - 1}%` : `${AURORA[n]!.from}% or more`)

/** A forecast this old says nothing about now. */
export const AURORA_OLD_MS = 2 * 3_600_000

/** The aurora as areas for the map. */
export function auroraRegions(a: Aurora | null, now: number, strength = 1): PaintedRegion[] {
  if (!a || now - Date.parse(a.at) > AURORA_OLD_MS) return []
  return AURORA.flatMap(({ color, opacity }, level) => {
    const rings = a.strips.filter(([l]) => l === level).flatMap(([, lat, west, east]) => {
      const box = { south: Math.max(-90, lat - 0.5), north: Math.min(90, lat + 0.5) }
      // Short ones follow the curve of the latitude, and only one is lost at the edge of the map.
      const parts = []
      for (let at = west - 0.5; at < east + 0.5; at += 15) parts.push(boxOutline({ ...box, west: Math.max(-180, at), east: Math.min(180, east + 0.5, at + 15) }, 3))
      return parts
    })
    return rings.length ? [{ region: { code: `aurora-${level}`, name: "Aurora", rings }, title: `Aurora overhead: ${band(level)} likely`, color, opacity: opacity * strength }] : []
  })
}
/** Megahertz each step starts at, the lower end of an amateur band, with that band and its color. */
export const USABLE = [
  { from: 0, band: "", color: "#46307e" },
  { from: 3.5, band: "80 m", color: "#3f4889" },
  { from: 7, band: "40 m", color: "#31688e" },
  { from: 10.1, band: "30 m", color: "#26838e" },
  { from: 14, band: "20 m", color: "#1f9e89" },
  { from: 18.068, band: "17 m", color: "#35b779" },
  { from: 21, band: "15 m", color: "#6ece58" },
  { from: 24.89, band: "12 m", color: "#b5de2b" },
  { from: 28, band: "10 m", color: "#fde725" },
  { from: 50, band: "6 m", color: "#f98e09" },
] as const
const usableStep = (tenths: number) => USABLE.filter((s) => tenths / 10 >= s.from).length - 1
export const USABLE_KINDS = [["", "Off"], ["far", "Over 3000 km"], ["up", "Straight up (NVIS)"]] as const
/** The files come every ten minutes, some 20 minutes after their time. Older than this, they say little about now. */
export const USABLE_OLD_MS = 2 * 3_600_000

/** The highest usable frequency as areas for the map, one for each step that occurs. */
export function usableRegions(u: Usable | null, kind: SkyChoice["usable"], now: number): PaintedRegion[] {
  if (!u || !kind || now - Date.parse(u.at) > USABLE_OLD_MS) return []
  const steps = u[kind].map(usableStep)
  return USABLE.flatMap(({ from, band, color }, step) => {
    const rings = []
    for (let row = 0; row < 72; row++) for (let at = 0; at < 72; at++) {
      if (steps[row * 72 + at] !== step) continue
      const start = at
      // Short ones follow the curve of the latitude.
      while (at + 1 < 72 && at + 1 - start < 3 && steps[row * 72 + at + 1] === step) at++
      rings.push(boxOutline({ south: row * 2.5 - 90, north: row * 2.5 - 87.5, west: start * 5 - 180, east: at * 5 - 175 }, 3))
    }
    const upTo = USABLE[step + 1]?.from
    const mhz = !from ? `below ${upTo} MHz` : upTo ? `${from} to ${upTo} MHz` : `${from} MHz or more`
    return rings.length ? [{ region: { code: `usable-${step}`, name: "Highest usable frequency", rings }, title: `Highest usable frequency ${kind === "far" ? "over 3000 km" : "straight up"}: ${mhz}${band && `, up to ${band}`}`, color, opacity: 0.4 }] : []
  })
}
/** The steps that are on the map. */
export const usableLegend = (u: Usable, kind: "far" | "up") => {
  const has = new Set(u[kind].map(usableStep))
  return USABLE.flatMap((s, n) => (has.has(n) ? [{ color: s.color, text: s.band || "below 80 m" }] : []))
}
export function usableNote(u: Usable, kind: "far" | "up", now: number): { text: string; late: boolean } {
  const at = Date.parse(u.at)
  const late = now - at > USABLE_OLD_MS
  return { text: `Highest usable band ${kind === "far" ? "over 3000 km" : "straight up"} at ${u.at.slice(11, 16)} UTC, ${ageText(at, now)}${late ? ": too old to draw" : ":"}`, late }
}
/** Decibels (dBZ) each level of the radar starts at, as the shell sends them, and its color. */
export const RADAR = [
  { from: 20, color: "#2f9e8f", opacity: 0.4, text: "light" },
  { from: 35, color: "#e0a21b", opacity: 0.55, text: "moderate" },
  { from: 50, color: "#d6336c", opacity: 0.7, text: "heavy" },
] as const
export const RADAR_EVERY_MS = 10 * 60_000
/** Older than this, the next one did not come. */
export const RADAR_LATE_MS = 15 * 60_000
/** Rain this old has moved on, so it is not drawn. */
export const RADAR_OLD_MS = 30 * 60_000

/** The radar's echoes as areas for the map. */
export function radarRegions(r: Radar | null, now: number): PaintedRegion[] {
  if (!r || now - Date.parse(r.at) > RADAR_OLD_MS) return []
  return RADAR.flatMap(({ color, opacity, text, from }, level) => {
    const rings = r.boxes.filter(([l]) => l === level).map(([, south, north, west, east]) => boxOutline({ south: south / 10, north: north / 10, west: west / 10, east: east / 10 }, 3))
    return rings.length ? [{ region: { code: `radar-${level}`, name: "Weather radar", rings }, title: `Weather radar: ${text} echoes, from ${from} dBZ`, color, opacity }] : []
  })
}
export const radarLegend = RADAR.map((r) => ({ color: r.color, text: `${r.text}, from ${r.from} dBZ` }))

/** `Weather radar of the US at 07:32 UTC, 4 min ago`, and whether to worry about its age. */
export function radarNote(r: Radar, now: number): { text: string; late: boolean } {
  const at = Date.parse(r.at)
  const old = now - at > RADAR_OLD_MS
  return { text: `Weather radar of the US at ${r.at.slice(11, 16)} UTC, ${ageText(at, now)}${old ? ": too old to draw" : ""}`, late: now - at > RADAR_LATE_MS }
}
export const auroraLegend = AURORA.map((a, n) => ({ color: a.color, text: band(n) }))
