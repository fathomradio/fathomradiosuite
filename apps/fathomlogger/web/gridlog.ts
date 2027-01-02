// Which grids the profile had, and since when. Kept on this computer only.

/** From `at` on, new contacts were logged from `grid`. */
export type GridChange = { at: number; grid: string; from: "gps" | "hand" }

const KEY = "fathomlogger.grids"
const MOST = 50
type Store = Pick<Storage, "getItem" | "setItem">

/** Newest first. */
export function readGrids(store: Store = localStorage): GridChange[] {
  try {
    const all: unknown = JSON.parse(store.getItem(KEY) ?? "[]")
    if (!Array.isArray(all)) return []
    return all.filter((c): c is GridChange => Number.isFinite(c?.at) && typeof c.grid === "string" && (c.from === "gps" || c.from === "hand")).slice(0, MOST)
  } catch {
    return []
  }
}

/** Notes the profile's grid when it is not the newest one already. An empty grid is a change too. */
export function noteGrid(grid: string, gps: string | null | undefined, now: number, store: Store = localStorage): GridChange[] {
  const all = readGrids(store)
  const same = (a: string, b: string) => a.toUpperCase() === b.toUpperCase()
  if (all.length ? same(all[0]!.grid, grid) : !grid) return all
  const next = [{ at: now, grid, from: grid && gps && same(gps, grid) ? ("gps" as const) : ("hand" as const) }, ...all].slice(0, MOST)
  store.setItem(KEY, JSON.stringify(next))
  return next
}

/** `2026-12-24 03:20 UTC` */
export const gridTime = (at: number) => `${new Date(at).toISOString().slice(0, 16).replace("T", " ")} UTC`
