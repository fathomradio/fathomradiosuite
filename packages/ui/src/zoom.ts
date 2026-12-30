// SPDX-License-Identifier: GPL-2.0-or-later

/** How large a window can be drawn, in percent. No DOM here. */
export const ZOOMS = [50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200] as const

/** The next size up or down, and the same one at either end. */
export function stepZoom(percent: number, by: 1 | -1): number {
  const next = by > 0 ? ZOOMS.find((z) => z > percent) : ZOOMS.filter((z) => z < percent).at(-1)
  return next ?? percent
}

/** What was kept, or 100 for anything that is not a size. */
export function readZoom(kept: string | null): number {
  const percent = Number(kept)
  return ZOOMS.some((z) => z === percent) ? percent : 100
}

type Key = Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "altKey">

/** Ctrl or Cmd with +, - or 0, as in a browser. */
export function zoomKey({ key, ctrlKey, metaKey, altKey }: Key): 1 | -1 | 0 | null {
  if (ctrlKey === metaKey || altKey) return null
  if (key === "+" || key === "=") return 1
  if (key === "-" || key === "_") return -1
  return key === "0" ? 0 : null
}
