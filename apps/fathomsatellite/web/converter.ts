// Frequency converters between the antenna and the radio. No DOM here.
import type { Band } from "./transmitters.ts"

/** As the operator writes them: `2400-2450: 2256`. Several are parted by commas. */
export interface Converters { receive: string; transmit: string }
export const NO_CONVERTERS: Converters = { receive: "", transmit: "" }

export interface Converter {
  /** What is on the air, Hz. */
  band: Band
  /** How much lower the radio is, Hz. Below 0 the radio is higher. */
  shift: number
}

/** What a radio can be set to, Hz. */
const LOWEST = 1e6
const MAX = 200

/** The converters, or null when the text does not say any or the radio would get no frequency. */
export function parseConverters(text: string): Converter[] | null {
  const read = text.split(",").map(p => p.trim()).filter(Boolean).map((p): Converter | null => {
    const m = /^(\d+(?:\.\d+)?)\s*(?:-|–|to)\s*(\d+(?:\.\d+)?)\s*:\s*([-−]?\d+(?:\.\d+)?)$/.exec(p)
    if (!m) return null
    const [low, high, shift] = [m[1], m[2], m[3]!.replace("−", "-")].map(x => Math.round(Number(x) * 1e6)) as [number, number, number]
    return low < high && low - shift >= LOWEST && shift !== 0 ? { band: [low, high], shift } : null
  })
  return read.every((c): c is Converter => c !== null) ? read : null
}

/** How much lower the radio is than this band. 0 without a converter for all of it. */
export const shiftFor = (text: string, band: Band | null | undefined) =>
  band ? parseConverters(text)?.find(c => c.band[0] <= band[0] && band[1] <= c.band[1])?.shift ?? 0 : 0

const mhz = (hz: number) => String(Number((hz / 1e6).toFixed(6)))
/** What the text means, for the operator to compare with the converter. */
export function explain(text: string, verb: "received" | "transmitted"): string {
  const read = parseConverters(text)
  if (!read) return "Enter a range and the converter's frequency in MHz, such as 2400-2450: 2256."
  return read.map(({ band: [low, high], shift }) =>
    `${mhz(low)} to ${mhz(high)} MHz is ${verb} with the radio on ${mhz(low - shift)} to ${mhz(high - shift)} MHz.`).join(" ")
}

export function parseStored(v: unknown): Converters {
  const has = v && typeof v === "object" ? v as Record<string, unknown> : {}
  const text = (x: unknown) => typeof x === "string" ? x.slice(0, MAX) : ""
  return { receive: text(has.receive), transmit: text(has.transmit) }
}
