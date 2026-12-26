// How a station is keyed, in words and in rows for a drawing.
import type { Keying, Lengths } from "./types.ts"

/** Seconds shown in one row, and the most rows. */
export const ROW_S = 6
export const MOST_ROWS = 3

/** The last seconds, cut into rows. Each bar is where it starts and how long it is, in seconds of its row. */
export function keyingRows(marks: Keying["marks"]): [number, number][][] {
  if (!marks.length) return []
  const end = marks.at(-1)![0] + marks.at(-1)![1]
  const count = Math.min(MOST_ROWS, Math.max(1, Math.ceil((end - marks[0]![0]) / ROW_S)))
  const start = end - count * ROW_S
  return Array.from({ length: count }, (_, row) => {
    const from = start + row * ROW_S
    return marks.flatMap(([at, length]): [number, number][] => {
      // One that runs over the edge shows in both rows.
      const left = Math.max(0, at - from)
      const right = Math.min(ROW_S, at + length - from)
      return right > left ? [[left, right - left]] : []
    })
  })
}

const STYLES = {
  machine: "a computer or a keyer's memory",
  keyer: "an electronic keyer, spaced by hand",
  semiAutomatic: "a semi-automatic key: even dits, dahs by hand",
  straightKey: "a straight key",
}
const SHORT = { machine: "machine", keyer: "keyer", semiAutomatic: "semi-automatic key", straightKey: "straight key" }

/** For the button of a row. */
export const styleName = (k: Keying) => (k.style ? SHORT[k.style] : "")

/** How it seems to be sent, and what stands out in it. */
export function styleText(k: Keying): string {
  const traits: string[] = []
  if (k.dahs.count >= 5 && k.dahs.mean > 3.7) traits.push("long dahs")
  if (k.dahs.count >= 5 && k.dahs.mean < 2.5) traits.push("short dahs")
  if (k.between.count >= 5 && k.between.mean > 4.2) traits.push("wide pauses between letters")
  if (k.between.count >= 5 && k.between.mean < 2.5) traits.push("letters close together")
  const way = k.style ? `Sounds like ${STYLES[k.style]}.` : "The way of sending is unclear: too little was heard, or noise blurs it."
  return traits.length ? `${way} Stands out: ${traits.join(", ")}.` : way
}

/** What each kind is, how long the book has it, and what was measured. */
export const kinds = (k: Keying): { name: string; book: number; heard: Lengths }[] =>
  [
    { name: "Dits", book: 1, heard: k.dits },
    { name: "Dahs", book: 3, heard: k.dahs },
    { name: "Gaps inside letters", book: 1, heard: k.inside },
    { name: "Gaps between letters", book: 3, heard: k.between },
    { name: "Gaps between words", book: 7, heard: k.words },
  ].filter((kind) => kind.heard.count > 0)
