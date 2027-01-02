import type { QtcLine, QtcSeries, QtcView } from "./api.ts"

/** The most QTCs in one series. */
export const QTC_SERIES = 10

/** `1307 DA1AA 431`, as it is typed and sent. */
export const qtcText = (l: QtcLine): string => `${l.time} ${l.call} ${l.number}`

/** The lines with something on them. */
export const typedQtcs = (text: string): string[] => text.split("\n").map((l) => l.trim()).filter(Boolean)

/** `3/7` or `3 7` as it is heard. Null when it is neither. */
export function seriesHeard(text: string): { number: number; count: number } | null {
  const found = /^\s*(\d{1,4})\s*[/ ]\s*(\d{1,2})\s*$/.exec(text)
  if (!found) return null
  const [number, count] = [Number(found[1]), Number(found[2])]
  return number > 0 && count > 0 && count <= QTC_SERIES ? { number, count } : null
}

/** Whether QTCs are sent to a station or taken from it, when only one of them can be. */
export function onlyWay(v: Pick<QtcView, "noSending" | "noTaking">): "send" | "take" | null {
  if (v.noSending && !v.noTaking) return "take"
  if (v.noTaking && !v.noSending) return "send"
  return null
}

/** `1028 · sent 3/7 to DL1XYZ on 15M`. */
export const seriesLine = (s: QtcSeries): string =>
  `${s.time.replace(/^(\d{2}):?(\d{2}).*$/, "$1$2")} · ${s.sent ? "sent" : "taken"} ${s.number}/${s.lines.length} ${s.sent ? "to" : "from"} ${s.call}${s.band ? ` on ${s.band}` : ""}`
