// ICS 213 forms in the received text. Reading what they say is the backend's part.

import type { Row } from "./decodes.ts"

/** A place where a form begins, with all that its signal sent up to the next one. */
export type Found = { key: number; atMs: number; hz: number | null; text: string; /** Its last line came. */ whole: boolean }

const TITLE = "ICS 213 GENERAL MESSAGE"
const END = "END MESSAGE"
const is = (line: string, what: string) => line.trim().toUpperCase() === what

/** The forms in the text, the newest first. Lines that the window broke are put together again. */
export function formsIn(rows: Row[]): Found[] {
  const lines = new Map<number, { row: Row; text: string; more: boolean }[]>()
  for (const row of rows) {
    if (row.signal === null || row.kind !== "text" || row.hz === null) continue
    const of = lines.get(row.signal) ?? []
    const last = of.at(-1)
    if (last?.more) of[of.length - 1] = { row: last.row, text: last.text + row.text, more: row.broken !== undefined }
    else of.push({ row, text: row.text, more: row.broken !== undefined })
    const line = of.at(-1)!
    if (row.broken === " " && !line.text.endsWith(" ")) line.text += " "
    lines.set(row.signal, of)
  }
  const found: Found[] = []
  for (const of of lines.values()) {
    const starts = of.flatMap((line, n) => (is(line.text, TITLE) ? [n] : []))
    starts.forEach((start, n) => {
      const part = of.slice(start, starts[n + 1])
      found.push({
        key: part[0]!.row.key, atMs: part[0]!.row.atMs, hz: part[0]!.row.hz,
        text: part.map((line) => line.text.trimEnd()).join("\n"), whole: part.some((line) => is(line.text, END)),
      })
    })
  }
  return found.sort((a, b) => b.key - a.key)
}
