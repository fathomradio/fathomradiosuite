// Working from a park or summit, or working the stations that are at one.
import type { Activation } from "./activations.ts"

export const FIELD_MODES = [["", "Neither"], ["activate", "Activating"], ["hunt", "Hunting"]] as const
export type FieldMode = (typeof FIELD_MODES)[number][0]
export const FIELD_KEY = "fathomlogger.field.mode"
export const readFieldMode = (store: Pick<Storage, "getItem">): FieldMode => FIELD_MODES.find(([m]) => m === store.getItem(FIELD_KEY))?.[0] ?? ""

/** While hunting only stations at a park or summit show that still count here today. */
export const huntable = (s: { dupe: boolean; activations: Activation[] }): boolean =>
  !s.dupe && s.activations.length > 0 && s.activations.some((a) => a.status !== "today")

/** What the mode misses on the entry line, or null. The operator can log it all the same. */
export function fieldGap(mode: FieldMode, line: { call: string; theirRef: string; myRef: string }): { field: "theirRef" | "myRef"; text: string } | null {
  if (mode === "activate" && !line.myRef.trim()) return { field: "myRef", text: "You are activating, but My ref is empty" }
  if (mode === "hunt" && !line.theirRef.trim()) return { field: "theirRef", text: `You are hunting, but no park or summit is given for ${line.call.trim().toUpperCase()}` }
  if (mode === "hunt" && line.myRef.trim()) return { field: "myRef", text: `You are hunting, but My ref says you are at ${line.myRef.trim().toUpperCase()}` }
  return null
}

/** What the battery's meter showed. */
export type Reading = { at: number; percent: number }
export type Battery = { readings: Reading[]; /** Amp hours, when full. */ capacity: number | null; /** Average amps, transmitting and receiving together. */ amps: number | null }
export const NO_BATTERY: Battery = { readings: [], capacity: null, amps: null }
export const BATTERY_KEY = "fathomlogger.field.battery"

const HOUR = 3_600_000
/** Older readings belong to another outing. */
const KEEP = 24 * HOUR
const positive = (n: unknown): number | null => (typeof n === "number" && Number.isFinite(n) && n > 0 && n <= 10_000 ? n : null)

/** A typed number, with a comma or a point. Null for anything else. */
export function typedNumber(text: string): number | null {
  const plain = text.trim().replace(",", ".").replace(/\s*%$/, "")
  return /^\d+(\.\d+)?$/.test(plain) ? Number(plain) : null
}

export function readBattery(store: Pick<Storage, "getItem">, now: number): Battery {
  try {
    const kept = JSON.parse(store.getItem(BATTERY_KEY) ?? "null") as Partial<Battery> | null
    const readings = (Array.isArray(kept?.readings) ? kept.readings : []).filter((r): r is Reading =>
      typeof r?.at === "number" && r.at <= now && now - r.at < KEEP && typeof r.percent === "number" && r.percent >= 0 && r.percent <= 100)
    return { readings, capacity: positive(kept?.capacity), amps: positive(kept?.amps) }
  } catch {
    return NO_BATTERY
  }
}

/** With one more reading. A higher one than the last starts over: the battery was charged or changed. */
export function withReading(b: Battery, percent: number, at: number): Battery {
  const last = b.readings.at(-1)
  return { ...b, readings: [...(last && percent > last.percent ? [] : b.readings), { at, percent }] }
}

/**
 * What is left now, and for how long. Two readings at least ten minutes and
 * one percent apart give the use so far. Before that, the typed capacity and
 * average current do. Null without a reading.
 */
export function batteryNow(b: Battery, now: number): { percent: number; leftMs: number | null; from: "readings" | "typed" | null } | null {
  const [first, last] = [b.readings[0], b.readings.at(-1)]
  if (!first || !last) return null
  const measured = last.at - first.at >= HOUR / 6 && first.percent - last.percent >= 1
  const perMs = measured ? (first.percent - last.percent) / (last.at - first.at) : b.capacity && b.amps ? (b.amps / b.capacity) * (100 / HOUR) : null
  if (perMs === null) return { percent: last.percent, leftMs: null, from: null }
  const percent = Math.max(0, last.percent - perMs * (now - last.at))
  return { percent, leftMs: percent / perMs, from: measured ? "readings" : "typed" }
}

export function batteryText(b: Battery, now: number): string {
  const is = batteryNow(b, now)
  if (!is) return "Battery"
  const last = b.readings.at(-1)!
  const clock = new Date(last.at).toISOString().slice(11, 16)
  if (is.leftMs === null) return `Battery ${Math.round(last.percent)}% at ${clock}`
  const minutes = Math.floor(is.leftMs / 60_000)
  const left = minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`
  return `Battery about ${Math.round(is.percent)}%, ${left} left ${is.from === "readings" ? "at the use so far" : "by the numbers you typed"}`
}
