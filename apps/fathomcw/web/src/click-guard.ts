// Rules for turning mouse clicks into radio moves, kept apart from App.tsx so
// they can be tested on their own.

/** A drag that moved further than this (CSS px) is not a click. */
export const DRAG_SLOP_PX = 4

/** Identical QSY requests closer together than this are sent once. */
export const QSY_COALESCE_MS = 250

/** Two presses closer than this count as a double-click where the browser gives no click count. */
export const DOUBLE_CLICK_MS = 500

export type ClickMode = "tune" | "follow"

/**
 * What a click does. `detail` is the browser's click count: the second and
 * third clicks of a double-click arrive as clicks with detail 2 and 3, so only
 * the first counts. A double-click only adds anything when single clicks just
 * follow; in "tune" mode the first click already tuned.
 */
export function clickAction(mode: ClickMode, detail: number, doubleClick: boolean): "tune" | "follow" | "none" {
  if (doubleClick) return mode === "follow" ? "tune" : "none"
  if (detail > 1) return "none"
  return mode === "tune" ? "tune" : "follow"
}

/** True when the pointer travelled far enough between down and up to be a drag. */
export function movedTooFar(from: { x: number; y: number } | null, x: number, y: number, slop = DRAG_SLOP_PX): boolean {
  if (!from) return false
  return Math.hypot(x - from.x, y - from.y) > slop
}

/**
 * Shares one in-flight request between identical calls made within `windowMs`
 * of each other. Returns the first call's promise to the repeats.
 */
export class Coalescer<T> {
  private last: { key: string; at: number; result: Promise<T> } | null = null
  private readonly windowMs: number
  private readonly now: () => number

  constructor(windowMs = QSY_COALESCE_MS, now: () => number = () => Date.now()) {
    this.windowMs = windowMs
    this.now = now
  }

  run(key: string, send: () => Promise<T>): Promise<T> {
    const at = this.now()
    const last = this.last
    if (last && last.key === key && at - last.at < this.windowMs) return last.result
    const result = send()
    this.last = { key, at, result }
    return result
  }
}
