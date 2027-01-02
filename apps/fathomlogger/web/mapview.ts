// How the map is shown, kept on this computer.

import { buildCells, type CellState, type LiveKind } from "@fathom/map/cells"
import { parseDisplay, type MapDisplay } from "@fathom/map/display"
import type { LatLon } from "@fathom/map/geo"
import { projectionChoices, type Projection, type ProjectionChoice } from "@fathom/map/projection"
import type { StationRow } from "@fathom/map/stations"
import { parseSavedViews, type SavedView } from "@fathom/map/view"
import type { SpotRow } from "./bus.ts"

const DISPLAY_KEY = "fathomlogger.map.display"
const PROJECTION_KEY = "fathomlogger.map.projection"
const VIEWS_KEY = "fathomlogger.map.views"

type Store = Pick<Storage, "getItem" | "setItem">

export const readDisplay = (store: Store = localStorage): MapDisplay => parseDisplay(store.getItem(DISPLAY_KEY))
export const saveDisplay = (display: MapDisplay, store: Store = localStorage) => store.setItem(DISPLAY_KEY, JSON.stringify(display))

export const readProjection = (store: Store = localStorage) => store.getItem(PROJECTION_KEY) ?? "mercator"
export const saveProjection = (id: ProjectionChoice["id"], store: Store = localStorage) => store.setItem(PROJECTION_KEY, id)

/** The chosen projection, or Mercator while it needs a home that is not set. */
export function projectionFor(id: string, home: LatLon | undefined): Projection {
  return projectionChoices(home).find((c) => c.id === id)?.projection ?? { kind: "mercator" }
}

export const readViews = (store: Store = localStorage) => parseSavedViews(store.getItem(VIEWS_KEY) ?? "")
export const saveViews = (views: (SavedView | undefined)[], store: Store = localStorage) => store.setItem(VIEWS_KEY, JSON.stringify(views))

/** What a spot is on the map. Only a decoded message says whom it is for, so any other spot has no color of its own. */
export function trafficOf(spot: Pick<SpotRow, "decode">, own: string | null | undefined): LiveKind | undefined {
  const words = spot.decode?.message.trim().toUpperCase().split(/\s+/)
  if (!words) return undefined
  if (own && words[0] === own.toUpperCase()) return "own"
  if (words[0] !== "CQ") return "conversation"
  // `CQ DX K1ABC FN31`, `CQ NA K1ABC FN31`, `CQ 123 K1ABC FN31`
  return /^([A-Z]{1,4}|\d{3})$/.test(words[1] ?? "") ? "directed-cq" : "cq"
}

/** Cells for the rows that are shown. Nobody has heard a beacon because its turn has come, or a park because it is on a list. */
export function cellsOf(rows: StationRow[], display: MapDisplay, home: LatLon | undefined, now: number): CellState[] {
  if (!display.cells.on) return []
  return buildCells(rows.map((r) => r.observation).filter((o) => o.layer !== "beacons" && o.layer !== "places"), {
    now, home, mode: display.cells.mode, precision: display.cells.precision,
    liveHorizonSeconds: display.cells.minutes * 60, logLayers: ["worked", "confirmed"],
  })
}
