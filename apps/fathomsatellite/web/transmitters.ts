// Published transmitter data, and which satellites fit what the operator wants. No DOM here.
import { heardHz, sendHz } from "./passes.ts"

export type Kind = "fm" | "linear" | "digital" | "sstv" | "cw" | "other"
/** Hz, low end first. */
export type Band = [low: number, high: number]

export interface Transmitter {
  satellite: number
  description: string
  kind: Kind
  mode: string
  downlink: Band | null
  uplink: Band | null
  uplinkMode: string | null
  inverting: boolean
  baud: number | null
  amateur: boolean
  unconfirmed: boolean
  /** YYYY-MM-DD */
  updated: string
}

export const KINDS: Record<Kind, string> = { fm: "FM", linear: "Linear (SSB and CW)", digital: "Digital", sstv: "SSTV", cw: "CW beacon", other: "Other" }

/** What a satellite must offer to be searched. */
export interface Wish {
  kind: Kind | "any"
  /** There is something to transmit to. */
  uplink: boolean
  /** What the receiver covers, such as `144-148, 420-450`, MHz. Empty is everything. */
  receive: string
  /** What the transmitter covers, in the same form. */
  transmit: string
}
export const ANY: Wish = { kind: "any", uplink: false, receive: "", transmit: "" }

export function parseWish(v: unknown): Wish {
  const w = (v && typeof v === "object" ? v : {}) as Partial<Record<keyof Wish, unknown>>
  return {
    kind: typeof w.kind === "string" && Object.hasOwn(KINDS, w.kind) ? w.kind as Kind : "any",
    uplink: w.uplink === true,
    receive: typeof w.receive === "string" ? w.receive.slice(0, 200) : "",
    transmit: typeof w.transmit === "string" ? w.transmit.slice(0, 200) : "",
  }
}

/** The ranges in Hz, or null when the text is not a list of ranges. */
export function parseRanges(text: string): Band[] | null {
  const parts = text.split(",").map(p => p.trim()).filter(Boolean)
  const bands = parts.map(p => /^(\d+(?:\.\d+)?)\s*(?:-|–|to)\s*(\d+(?:\.\d+)?)$/.exec(p)).map(m => m && [Number(m[1]) * 1e6, Number(m[2]) * 1e6] as Band)
  return bands.every((b): b is Band => b !== null && b[0] < b[1]) ? bands : null
}

/** Whether any part of a published band is inside the ranges. */
export const overlaps = (band: Band | null, ranges: readonly Band[]) =>
  band !== null && ranges.some(([low, high]) => band[1] >= low && band[0] <= high)

/** Whether one transmitter offers all that is wanted. */
export function fits(t: Transmitter, wish: Wish): boolean {
  if (wish.kind !== "any" && t.kind !== wish.kind) return false
  if (wish.uplink && !t.uplink) return false
  const receive = parseRanges(wish.receive)
  const send = parseRanges(wish.transmit)
  return (!receive?.length || overlaps(t.downlink, receive)) && (!wish.uplink || !send?.length || overlaps(t.uplink, send))
}

/**
 * The transmitter to listen to first: one that is confirmed, that the
 * receiver covers and, when there is one, that the operator can also send to.
 */
export function firstChoice(list: readonly Transmitter[], wish: Wish): Transmitter | undefined {
  const receive = parseRanges(wish.receive) ?? []
  const send = parseRanges(wish.transmit) ?? []
  const heard = list.filter(t => t.downlink && !t.unconfirmed && (!receive.length || overlaps(t.downlink, receive)))
  return heard.find(t => fits(t, { ...wish, receive: "", transmit: "" }) && overlaps(t.uplink, send)) ?? heard.find(t => fits(t, { ...wish, receive: "", transmit: "" })) ?? heard[0]
}

/** An access tone named in the description. The published data has no field for it. */
export function toneIn(description: string): number | undefined {
  const m = /(?:ctcss|tone|\bpl\b)\D{0,12}(\d{2,3}(?:\.\d)?)(?!\d|[\d.]*\s*[kM]Hz)|\b(\d{2,3}(?:\.\d)?)\s*(?:hz)?\s*(?:ctcss|tone|pl\b)/i.exec(description)
  const hz = Number(m?.[1] ?? m?.[2])
  return hz >= 67 && hz <= 254.1 ? hz : undefined
}

/** What reads a signal, and FathomDigital's name for the mode when it has it. */
export interface Reader { name: string; mode?: string }
const PACKET = /packet|ax\.?25|aprs|digipeat|digi\b|bbs|pacsat|\bbroadcast\b/i
const TELEMETRY = /telemetry|\btlm\b|beacon|funcube|\bduv\b/i

const FSK: Record<number, string> = { 1200: "fsk-1200", 2400: "fsk-2400", 4800: "fsk-4800", 9600: "packet-9600", 19200: "packet-19200" }

/**
 * The telemetry of the FUNcube satellites. The published list calls that of
 * FUNcube-1 (39444) only BPSK, and other satellites send other frames that way.
 */
export const isFuncube = (t: Transmitter) =>
  t.kind === "digital" && /^D?BPSK/i.test(t.mode) && t.baud === 1200 && !PACKET.test(t.description) && (t.satellite === 39444 || /funcube/i.test(t.description))

/** HADES-SA, UNNE-1B and HADES-L of AMSAT-EA, which send packets of their own kind in FM. */
const HADES = [68446, 101101, 101102]
const isHades = (t: Transmitter) => HADES.includes(t.satellite) && /^(FSK|SSDV)\b/i.test(t.mode) && [200, 400, 800, 1600].includes(t.baud ?? 0)

/**
 * What a published signal needs to be read. BPSK is used both for packets and
 * for telemetry frames, which one decoder does not both read, so it is named
 * only when the description says which it is.
 */
export function readerFor(t: Transmitter | undefined): Reader | undefined {
  if (!t) return undefined
  const mode = t.mode.toUpperCase(), all = `${t.mode} ${t.description}`
  if (isHades(t)) return { name: "HADES telemetry in FathomDigital", mode: "hades" }
  const own = /\b(FT8|FT4|B?PSK31|PSK63|PSK125|QPSK31|QPSK63)\b/.exec(all.toUpperCase())?.[1]
  if (own) return { name: `${own} in FathomDigital`, mode: own.replace("BPSK", "PSK").toLowerCase() }
  if (t.kind === "sstv") return { name: "SSTV", mode: "sstv" }
  if (t.kind === "cw") return { name: "CW in FathomCW" }
  if (t.kind !== "digital") return undefined
  if (isFuncube(t)) return { name: "FUNcube telemetry in FathomDigital", mode: "funcube" }
  const baud = t.baud ? `${t.baud} baud ` : ""
  if (/^D?BPSK/.test(mode)) {
    const packet = PACKET.test(all), telemetry = TELEMETRY.test(all)
    const known = packet && !telemetry && /^BPSK(?!\d)/.test(mode) && (t.baud === 1200 || t.baud === 2400)
    return { ...known && { mode: `bpsk-${t.baud}` }, name: `${baud}${mode.split(" ")[0]} ${packet === telemetry ? "(packet or telemetry, not said which)" : packet ? "packet" : "telemetry"}` }
  }
  if (/AFSK/.test(mode)) return { ...t.baud === 1200 && { mode: "packet-1200" }, name: `${baud}AFSK packet` }
  const fsk = /^G?M?FSK|^GMSK/.test(mode) && PACKET.test(all) && !TELEMETRY.test(all) ? FSK[t.baud ?? 0] : undefined
  return { ...fsk && { mode: fsk }, name: `${baud}${t.mode || "digital"}${TELEMETRY.test(all) && !PACKET.test(all) ? " telemetry" : PACKET.test(all) ? " packet" : ""}` }
}

/** Every transmitter by catalog number, the amateur ones first. */
export function bySatellite(all: readonly Transmitter[]): Map<number, Transmitter[]> {
  const map = new Map<number, Transmitter[]>()
  for (const t of [...all].sort((a, b) => Number(b.amateur) - Number(a.amateur))) map.set(t.satellite, [...map.get(t.satellite) ?? [], t])
  return map
}

const mhz = (hz: number) => (hz / 1e6).toFixed(4).replace(/(\.\d{3})0$/, "$1")
export const bandText = ([low, high]: Band) => low === high ? `${mhz(low)} MHz` : `${mhz(low)} to ${mhz(high)} MHz`
/** Where a published band is heard, or where to send to reach it, right now. */
export const corrected = (band: Band, rangeRateKmS: number, way: "down" | "up") =>
  bandText(band.map(hz => (way === "down" ? heardHz : sendHz)(hz, rangeRateKmS)) as Band)
/** Where to listen first: the middle of a passband. */
export const middle = ([low, high]: Band) => Math.round((low + high) / 2)
