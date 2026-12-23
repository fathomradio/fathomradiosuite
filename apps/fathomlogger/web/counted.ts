/** Which contacts count toward awards, the scorecard and needed spots. Empty asks for nothing. */
export type Counted = {
  station: string
  /** The start of the operator's own grid. */
  grid: string
  /** The first UTC minute, `2026-01-31T13:00`. */
  since: string
}
export const ALL_COUNT: Counted = { station: "", grid: "", since: "" }

const KEY = "fathomlogger.counted"

export function readCounted(store: Pick<Storage, "getItem">): Counted {
  try {
    const saved = JSON.parse(store.getItem(KEY) ?? "{}") as Partial<Record<keyof Counted, unknown>> | null
    const text = (value: unknown) => (typeof value === "string" ? value : "")
    return { station: text(saved?.station), grid: text(saved?.grid), since: text(saved?.since) }
  } catch {
    return ALL_COUNT
  }
}

export function saveCounted(store: Pick<Storage, "setItem">, counted: Counted): void {
  store.setItem(KEY, JSON.stringify(counted))
}

/** What the rule asks for in words, or empty when everything counts. */
export function countedText({ station, grid, since }: Counted): string {
  return [station.trim() && `made as ${station.trim().toUpperCase()}`, grid.trim() && `from ${grid.trim().toUpperCase()}`, since && `since ${since.replace("T", " ")} UTC`].filter(Boolean).join(", ")
}
