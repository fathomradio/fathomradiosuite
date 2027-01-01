// Which boxes the entry line shows, in what order and how wide.

import { nextLine, TAB_ORDER, type EntryField, type EntryFields } from "./entry.ts"

export const LABELS: Record<EntryField, string> = {
  call: "Call",
  rstSent: "RST sent",
  rstRcvd: "RST rcvd",
  exchangeSent: "Exch sent",
  exchangeRcvd: "Exch rcvd",
  comment: "Comment",
  theirRef: "Their ref",
  myRef: "My ref",
}

/** What each field is for, in words that need no experience. */
export const HINTS: Record<EntryField, string> = {
  call: "The other station's callsign",
  rstSent: "The signal report you gave: readability, strength and tone, such as 599 in CW or 59 in phone",
  rstRcvd: "The signal report you were given",
  exchangeSent: "What you sent in a contest, such as your zone or a serial number",
  exchangeRcvd: "What the other station sent in a contest",
  comment: "Anything you want to remember about the contact",
  theirRef: "The park, summit or island the other station is at, such as US-9998",
  myRef: "The park, summit or island you are at",
}

/** Widths in rem. The comment also takes what is left of its row. */
const WIDTH: Record<EntryField, number> = {
  call: 9, rstSent: 4, rstRcvd: 4, exchangeSent: 6, exchangeRcvd: 6, comment: 10, theirRef: 8, myRef: 8,
}
/** Below this a report or a call can no longer be read. */
const least = (field: EntryField) => (field === "rstSent" || field === "rstRcvd" ? 3.5 : 6)
const WIDEST = 30

export type Tiles = { order: EntryField[]; hidden: EntryField[]; widths: Record<EntryField, number> }

export const USUAL_TILES: Tiles = { order: [...TAB_ORDER], hidden: [], widths: WIDTH }

const KEY = "fathomlogger.entry.tiles"
const isField = (value: unknown): value is EntryField => TAB_ORDER.includes(value as EntryField)
const fit = (field: EntryField, width: unknown) =>
  typeof width === "number" && Number.isFinite(width) ? Math.min(WIDEST, Math.max(least(field), width)) : WIDTH[field]

export function readTiles(store: Pick<Storage, "getItem">): Tiles {
  try {
    const saved = JSON.parse(store.getItem(KEY) ?? "null") as Partial<Tiles> | null
    if (!saved || !Array.isArray(saved.order)) return USUAL_TILES
    return {
      order: [...new Set([...saved.order.filter(isField), ...TAB_ORDER])],
      // There is no contact without a call.
      hidden: Array.isArray(saved.hidden) ? TAB_ORDER.filter((f) => f !== "call" && saved.hidden!.includes(f)) : [],
      widths: Object.fromEntries(TAB_ORDER.map((f) => [f, fit(f, saved.widths?.[f])])) as Tiles["widths"],
    }
  } catch {
    return USUAL_TILES
  }
}

export function saveTiles(store: Pick<Storage, "setItem">, tiles: Tiles): void {
  store.setItem(KEY, JSON.stringify(tiles))
}

/** `tiles` with a box one place earlier or later. Tab follows the same order. */
export function moveTile(tiles: Tiles, field: EntryField, step: -1 | 1): Tiles {
  const at = tiles.order.indexOf(field)
  const to = at + step
  if (to < 0 || to >= tiles.order.length) return tiles
  const order = [...tiles.order]
  ;[order[at], order[to]] = [order[to], order[at]]
  return { ...tiles, order }
}

export const resizeTile = (tiles: Tiles, field: EntryField, by: number): Tiles => ({
  ...tiles, widths: { ...tiles.widths, [field]: fit(field, tiles.widths[field] + by) },
})

/**
 * The boxes to draw. A hidden one shows itself when it holds something that
 * would be logged, has a problem, a contest asks for it, or it is being typed in.
 */
export function tilesFor(tiles: Tiles, line: EntryFields, problems: readonly string[], contest: boolean, inUse: EntryField | null = null): EntryField[] {
  const blank = nextLine({ ...line, myRef: "" })
  const asks = (f: EntryField) => contest && (f === "exchangeSent" || f === "exchangeRcvd")
  return tiles.order.filter((f) => !tiles.hidden.includes(f) || line[f] !== blank[f] || problems.includes(f) || asks(f) || f === inUse)
}
