// Published transmitter data, and which satellites fit what the operator wants. No DOM here.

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
}
export const ANY: Wish = { kind: "any", uplink: false, receive: "" }

export function parseWish(v: unknown): Wish {
  const w = (v && typeof v === "object" ? v : {}) as Partial<Record<keyof Wish, unknown>>
  return {
    kind: typeof w.kind === "string" && Object.hasOwn(KINDS, w.kind) ? w.kind as Kind : "any",
    uplink: w.uplink === true,
    receive: typeof w.receive === "string" ? w.receive.slice(0, 200) : "",
  }
}

/** The ranges in Hz, or null when the text is not a list of ranges. */
export function parseRanges(text: string): Band[] | null {
  const parts = text.split(",").map(p => p.trim()).filter(Boolean)
  const bands = parts.map(p => /^(\d+(?:\.\d+)?)\s*(?:-|–|to)\s*(\d+(?:\.\d+)?)$/.exec(p)).map(m => m && [Number(m[1]) * 1e6, Number(m[2]) * 1e6] as Band)
  return bands.every((b): b is Band => b !== null && b[0] < b[1]) ? bands : null
}

/** Whether one transmitter offers all that is wanted. */
export function fits(t: Transmitter, wish: Wish): boolean {
  if (wish.kind !== "any" && t.kind !== wish.kind) return false
  if (wish.uplink && !t.uplink) return false
  const ranges = parseRanges(wish.receive)
  return !ranges?.length || (t.downlink !== null && ranges.some(([low, high]) => t.downlink![1] >= low && t.downlink![0] <= high))
}

/** Every transmitter by catalog number, the amateur ones first. */
export function bySatellite(all: readonly Transmitter[]): Map<number, Transmitter[]> {
  const map = new Map<number, Transmitter[]>()
  for (const t of [...all].sort((a, b) => Number(b.amateur) - Number(a.amateur))) map.set(t.satellite, [...map.get(t.satellite) ?? [], t])
  return map
}

const mhz = (hz: number) => (hz / 1e6).toFixed(4).replace(/(\.\d{3})0$/, "$1")
export const bandText = ([low, high]: Band) => low === high ? `${mhz(low)} MHz` : `${mhz(low)} to ${mhz(high)} MHz`
/** Where to listen first: the middle of a passband. */
export const middle = ([low, high]: Band) => Math.round((low + high) / 2)
