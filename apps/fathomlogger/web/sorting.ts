// Sorting a table by its headings.

import type { QslSource, Row } from "./api.ts"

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

export const LOG_COLUMNS = [
  ["date", "Date"], ["time", "UTC"], ["call", "Call"], ["band", "Band"], ["mode", "Mode"], ["mhz", "MHz"], ["rstSent", "Sent"],
  ["rstRcvd", "Rcvd"], ["exchange", "Exch"], ["theirRef", "Ref"], ["qsl", "QSL"], ["comment", "Comment"],
] as const
export type LogColumn = (typeof LOG_COLUMNS)[number][0]

/** For the preview. The window's logbook sorts by itself. */
export function logValue(r: Row, by: LogColumn): string | number {
  switch (by) {
    // A date or a time by itself would mix up the contacts of a day.
    case "date": return `${r.date} ${r.time}`
    case "time": return `${r.time} ${r.date}`
    case "band": case "mhz": return Number(r.mhz) || r.band
    case "exchange": return [r.exchangeSent, r.exchangeRcvd].filter(Boolean).join(" / ")
    case "qsl": return qslNames(r)
    default: return r[by]
  }
}

const QSL_SHORT: Record<QslSource, string> = { card: "Card", lotw: "LoTW", eqsl: "eQSL" }
export const qslNames = (r: Row) => (r.confirmations ?? []).map((source) => QSL_SHORT[source] ?? source).join(" ")
