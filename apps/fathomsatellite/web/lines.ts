// The lines on the map: how each kind looks, and the points they go through.
// No DOM and no clock here.
import type { MapObservation, ObservationStyle } from "@fathom/map/stations"
import type { Shared } from "./partners.ts"
import { clock, type Pass, type Position } from "./passes.ts"

export const LINES = [
  ["past", "Past ground track"], ["ahead", "Future ground track"], ["pass", "Selected pass"], ["shared", "While shared with a partner"], ["coverage", "Coverage"],
] as const
export type LineId = typeof LINES[number][0]

export const COLORS = [["amber", "Highlight color"], ["foam", "Second color"], ["ink", "Text color"], ["muted", "Muted color"]] as const
export type Color = typeof COLORS[number][0]
export const DASHES = [["solid", "Solid"], ["dashed", "Dashed"], ["dotted", "Dotted"]] as const
export type Dash = typeof DASHES[number][0]

export interface Line { color: Color; dash: Dash; width: number; opacity: number }
export type Lines = Record<LineId, Line>

export const DEFAULT_LINES: Lines = {
  past: { color: "muted", dash: "dotted", width: 1.5, opacity: 0.7 },
  ahead: { color: "foam", dash: "dashed", width: 1.5, opacity: 0.9 },
  pass: { color: "amber", dash: "solid", width: 2, opacity: 0.9 },
  shared: { color: "foam", dash: "solid", width: 5, opacity: 0.5 },
  coverage: { color: "foam", dash: "dotted", width: 1, opacity: 0.9 },
}
export const MAX_WIDTH = 8
/** Minutes of track that can be drawn before and after now. */
export const MAX_TRACK = 240

const one = <T extends string>(all: readonly (readonly [T, string])[], v: unknown, other: T) => all.find(([id]) => id === v)?.[0] ?? other
const within = (v: unknown, low: number, high: number, other: number) => typeof v === "number" && v >= low && v <= high ? v : other

/** Stored looks, with the first one for anything missing or out of range. */
export function parseLines(v: unknown): Lines {
  const stored = (v && typeof v === "object" ? v : {}) as Partial<Record<LineId, Partial<Record<keyof Line, unknown>> | null>>
  return Object.fromEntries(LINES.map(([id]) => {
    const { color, dash, width, opacity } = DEFAULT_LINES[id]
    const l = stored[id] ?? {}
    return [id, { color: one(COLORS, l.color, color), dash: one(DASHES, l.dash, dash), width: within(l.width, 0.5, MAX_WIDTH, width), opacity: within(l.opacity, 0, 1, opacity) }]
  })) as Lines
}

const style = (l: Line, more: ObservationStyle = {}): ObservationStyle => ({ ...l, color: `var(--color-${l.color})`, ...more })

export interface TrackPoint { utc: number; lat: number; lon: number }

/** Times from `from` to `to`, `every` seconds apart, always with both ends. */
export function times(from: number, to: number, every: number): number[] {
  const list: number[] = []
  for (let t = from; t < to; t += every) list.push(t)
  return [...list, to]
}

const MARK_S = 600

/** What the map shows for the satellites and the selected pass. */
export function mapItems({ satellites, circled, pass, track, windows, partners, lines, now, local }: {
  satellites: readonly { id: number; name: string; at: Position }[]
  /** Satellites with their coverage drawn: selected, tracked or under the pointer. */
  circled: ReadonlySet<number>
  pass: Pass | undefined
  /** The selected satellite around now, in order. */
  track: readonly TrackPoint[]
  /** The parts of the selected pass that a partner has too. */
  windows: readonly { with: Shared; track: readonly TrackPoint[] }[]
  partners: readonly { call: string; grid: string }[]
  lines: Lines
  now: number
  local: boolean
}): MapObservation[] {
  const common = { layer: "satellite", observedAt: now * 1000, predicted: true, source: "fathomsatellite" }
  const items: MapObservation[] = satellites.map(({ id, name, at }) => ({
    ...common,
    sourceId: `now:${id}`,
    label: at.sunlight === "full" ? name : `${name}, ${at.sunlight === "eclipse" ? "in the Earth's shadow" : "partly shaded"}`,
    text: name,
    position: { lat: at.lat, lon: at.lon },
    ...(circled.has(id) && { footprintKm: at.footprintKm }),
    style: style(lines.coverage, { size: 5 }),
  }))
  const line = (id: string, label: string, path: readonly TrackPoint[], look: ObservationStyle) => {
    if (path.length > 1) items.push({ ...common, sourceId: id, label, path: path.map(({ lat, lon }) => ({ lat, lon })), style: look })
  }
  if (pass) line("pass", `${pass.name} pass`, pass.track.map(([lat, lon]) => ({ utc: 0, lat, lon })), style(lines.pass, { arrow: true }))
  line("past", "Past ground track", track.filter(p => p.utc <= now), style(lines.past))
  line("ahead", "Future ground track", track.filter(p => p.utc >= now), style(lines.ahead, { arrow: true }))
  for (const { with: w, track: shared } of windows) {
    const { lat, lon } = shared[Math.floor(shared.length / 2)] ?? {}
    line(`shared:${w.call}:${w.start}`, `Shared with ${w.call}`, shared, style(lines.shared))
    if (lat !== undefined && lon !== undefined) {
      const from = clock(w.start, local).slice(11, 16)
      items.push({ ...common, sourceId: `sharedmark:${w.call}:${w.start}`, label: `Shared with ${w.call} from ${from} to ${clock(w.end, local).slice(11, 16)}`, text: `${w.call} ${from}`, position: { lat, lon }, style: style(lines.shared, { size: 3 }) })
    }
  }
  for (const { utc, lat, lon } of track) {
    if (utc % MARK_S !== 0 || utc === now) continue
    const time = clock(utc, local).slice(11, 16)
    items.push({ ...common, sourceId: `mark:${utc}`, label: `Here at ${time}`, text: time, position: { lat, lon }, style: style(utc < now ? lines.past : lines.ahead, { size: 2.5 }) })
  }
  for (const { call, grid } of partners) {
    items.push({ sourceId: `partner:${call}`, observedAt: now * 1000, layer: "partners", label: call, locator: grid, source: "fathomsatellite" })
  }
  return items
}
