// The marks of the NCDXF/IARU beacons on the map, by the clock of this computer.

import { beaconsNow } from "@fathom/map/beacons"

const KEY = "fathomlogger.map.beacons"
type Store = Pick<Storage, "getItem" | "setItem">
/** Off until the operator turns it on. */
export const readBeacons = (store: Store = localStorage) => store.getItem(KEY) === "on"
export const saveBeacons = (on: boolean, store: Store = localStorage) => store.setItem(KEY, on ? "on" : "off")

/** Whose turn it is on the bands shown, and whether that band has beacons at all. */
export function beaconText(now: number, band = ""): string {
  const turns = beaconsNow(now).filter((t) => !band || t.band === band.toLowerCase())
  if (!turns.length) return `No beacons on ${band.toLowerCase()}. They send on 20, 17, 15, 12 and 10 m`
  return `Beacons by this computer's clock: ${turns.map((t) => `${t.band} ${t.beacon.call}`).join(", ")}`
}

