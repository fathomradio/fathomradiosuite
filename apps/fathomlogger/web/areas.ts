// What the selected spot has to do with a part of the world: whom its CQ is
// for, and what its call stands for when nobody said where it is.

import type { MapViewProps } from "@fathom/map"
import { directedArea, entityArea } from "@fathom/map/directed"
import type { SpotRow } from "./bus.ts"
import { directedTo } from "./rules.ts"

type OutlinedArea = NonNullable<MapViewProps["areas"]>[number]

export const CQ_COLOR = "#eab308"
export const ENTITY_COLOR = "#a78bfa"

/** `placed` is whether the spot has a place on the map. */
export function spotAreas(spot: Pick<SpotRow, "call" | "comment" | "entity"> | undefined, placed: boolean): OutlinedArea[] {
  if (!spot) return []
  const word = directedTo(spot.comment)[0]
  const cq = word && directedArea(word)
  const entity = !placed && spot.entity ? entityArea(spot.entity) : undefined
  return [
    ...(cq ? [{ title: `${spot.call} calls CQ for ${cq.name}`, edge: cq.edge, color: CQ_COLOR }] : []),
    ...(entity ? [{ title: `${entity.name}, by the call. Where ${spot.call} is, is not known`, edge: entity.edge, color: ENTITY_COLOR }] : []),
  ]
}
