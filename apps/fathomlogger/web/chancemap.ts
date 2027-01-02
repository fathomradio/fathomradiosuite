// How often the log has each part of the world at this hour, in squares on
// the map.

import type { MapViewProps } from "@fathom/map"
import { boxOutline } from "@fathom/map/projection"
import type { ChanceMap, ChanceSquare } from "./api.ts"

type PaintedRegion = NonNullable<MapViewProps["regions"]>[number]

export type ChanceChoice = { on: boolean; season: boolean }
const KEY = "fathomlogger.map.chances"
type Store = Pick<Storage, "getItem" | "setItem">
export function readChanceChoice(store: Store = localStorage): ChanceChoice {
  try {
    const v = JSON.parse(store.getItem(KEY) ?? "null") as Partial<ChanceChoice> | null
    return { on: v?.on === true, season: v?.season !== false }
  } catch {
    return { on: false, season: true }
  }
}
export const saveChanceChoice = (choice: ChanceChoice, store: Store = localStorage) => store.setItem(KEY, JSON.stringify(choice))

/** Three steps, so that the picture can be read against its legend. */
export const STEPS = [
  { from: 0.3, text: "often", color: "#0f766e", opacity: 0.7 },
  { from: 0.1, text: "at times", color: "#14b8a6", opacity: 0.6 },
  { from: 0, text: "seldom, or too few days to tell", color: "#5eead4", opacity: 0.45 },
] as const

/** A square's bands that are shown, the surest first. */
export const bandsOf = (square: ChanceSquare, band: string) =>
  square.bands.filter((b) => !band || b.band === band.toUpperCase()).sort((a, b) => b.sure - a.sure)

const HIGH = 5
const WIDE = 10
export function chanceSquares(map: ChanceMap | null, band: string): PaintedRegion[] {
  if (!map) return []
  return map.squares.flatMap((s) => {
    const bands = bandsOf(s, band)
    if (!bands[0]) return []
    const step = STEPS.find((t) => bands[0]!.sure >= t.from)!
    const text = bands.slice(0, 4).map((b) => `${b.band} on ${b.worked} of ${b.active} days`).join(", ")
    return [{
      region: { code: `chance-${s.west} ${s.south}`, name: "Your log here", rings: [boxOutline({ south: s.south, north: s.south + HIGH, west: s.west, east: s.west + WIDE })] },
      title: `In your log at about ${String(map.hour).padStart(2, "0")} UTC: ${text}`, color: step.color, opacity: step.opacity,
    }]
  })
}

/** The line under the map. */
export function chanceMapText(map: ChanceMap, band: string): string {
  const hour = `${String(map.hour).padStart(2, "0")} UTC`
  if (!chanceSquares(map, band).length) return `Your log has nothing${band ? ` on ${band}` : ""} at about ${hour}`
  const rough = map.rough ? `. ${map.rough} without a grid stand in the middle of their country` : ""
  return `Your log at about ${hour}${band ? ` on ${band}` : ", the best band of each square"}: ${map.counted} contacts${rough}`
}
