// Sorting a table by its headings.

export type Sort<K extends string> = { by: K; down: boolean } | null

/** A click on a heading: up, down, then the usual order again. */
export function turned<K extends string>(sort: Sort<K>, by: K): Sort<K> {
  if (sort?.by !== by) return { by, down: false }
  return sort.down ? null : { by, down: true }
}

/** `rows` by what `value` says. Equal rows keep their order, and an empty one goes last either way. */
export function sortRows<T, K extends string>(rows: T[], sort: Sort<K>, value: (row: T, by: K) => string | number): T[] {
  if (!sort) return rows
  const sign = sort.down ? -1 : 1
  return rows
    .map((row) => ({ row, v: value(row, sort.by) }))
    .sort((a, b) => {
      if (a.v === "" || b.v === "") return Number(a.v === "") - Number(b.v === "")
      return sign * (typeof a.v === "number" && typeof b.v === "number" ? a.v - b.v : String(a.v).localeCompare(String(b.v), "en", { numeric: true }))
    })
    .map(({ row }) => row)
}
