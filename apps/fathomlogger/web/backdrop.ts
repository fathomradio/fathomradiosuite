// What lies behind the map: streets from OpenFreeMap, or relief and a picture
// from space that the app has with it.

import { useStreetMap, type Backdrop } from "@fathom/map"
import type { LatLon } from "@fathom/map/geo"
import type { Projection } from "@fathom/map/projection"
import { parseRelief, type ReliefChoice } from "@fathom/map/relief"
import { useRelief } from "@fathom/map/relief-map"
import type { StreetChoice } from "@fathom/map/streets"
import type { ViewState } from "@fathom/map/view"
import { useCallback } from "react"
import type { Backend } from "./api.ts"
import { streetNote } from "./streets.ts"

const KEY = "fathomlogger.map.relief"
type Store = Pick<Storage, "getItem" | "setItem">

export const readRelief = (store: Store = localStorage): ReliefChoice => parseRelief(store.getItem(KEY))
export const saveRelief = (choice: ReliefChoice, store: Store = localStorage) => store.setItem(KEY, JSON.stringify(choice))

type Props = {
  street: StreetChoice
  relief: ReliefChoice
  projection: Projection
  view: ViewState
  home?: LatLon
  now: Date
  backend: Pick<Backend, "streetTile">
  offline: boolean
}

/** Streets lie over relief. Where there are none, as on the round map, relief is what shows. */
export function useBackdrop({ street, relief, projection, view, home, now, backend, offline }: Props): { backdrop?: Backdrop; says: string } {
  // A new function when the network comes back, so that what failed is asked for again.
  const load = useCallback(({ z, x, y }: { z: number; x: number; y: number }) => backend.streetTile(z, x, y), [backend, offline])
  const streets = useStreetMap({ choice: street, projection, view, home, now, load })
  const behind = useRelief({ choice: relief, projection, view, home, now })
  const says = street.on ? streetNote({ round: projection.kind !== "mercator", offline, ...streets }) : ""
  return { backdrop: streets.backdrop ?? behind.backdrop, says: says || behind.problem }
}
