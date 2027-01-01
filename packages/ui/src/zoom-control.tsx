// SPDX-License-Identifier: GPL-2.0-or-later
import { useCallback, useEffect, useState } from "react"
import { Button } from "./button"
import { cn } from "./cn"
import { readZoom, stepZoom, ZOOMS, zoomKey } from "./zoom.ts"

const KEY = "fathom.zoom"

export type Zoom = { percent: number; step: (by: 1 | -1 | 0) => void }

/**
 * How large this window is drawn. `apply` is the window's own zoom and gets 1
 * for 100 %. Without it, as in a browser, nothing is done and no key is taken.
 * `name` tells windows of one app apart. Give a function that stays the same.
 */
export function useZoom(apply: ((factor: number) => Promise<unknown>) | null, name = "main"): Zoom | null {
  const key = `${KEY}.${name}`
  const [percent, setPercent] = useState(() => (apply ? readZoom(localStorage.getItem(key)) : 100))
  const step = useCallback((by: 1 | -1 | 0) => setPercent((now) => (by ? stepZoom(now, by) : 100)), [])
  useEffect(() => {
    if (!apply) return
    localStorage.setItem(key, String(percent))
    // A window that cannot be zoomed stays as it is.
    void apply(percent / 100).catch(() => undefined)
  }, [apply, key, percent])
  useEffect(() => {
    if (!apply) return
    const pressed = (e: KeyboardEvent) => {
      const by = zoomKey(e)
      if (by === null) return
      e.preventDefault()
      step(by)
    }
    window.addEventListener("keydown", pressed)
    return () => window.removeEventListener("keydown", pressed)
  }, [apply, step])
  return apply ? { percent, step } : null
}

/** Smaller, larger and back to 100 %. Nothing where the browser does it. */
export function ZoomControl({ zoom, className }: { zoom: Zoom | null; className?: string }) {
  if (!zoom) return null
  const { percent, step } = zoom
  return (
    <div role="group" aria-label="Zoom of this window" className={cn("flex items-center gap-2 text-sm", className)}>
      <Button variant="outline" size="sm" aria-label="Zoom out" title="Zoom out (Ctrl+−)" disabled={percent === ZOOMS[0]} onClick={() => step(-1)}>−</Button>
      <span className="w-12 text-center font-mono" aria-live="polite">{percent} %</span>
      <Button variant="outline" size="sm" aria-label="Zoom in" title="Zoom in (Ctrl++)" disabled={percent === ZOOMS.at(-1)} onClick={() => step(1)}>+</Button>
      <Button variant="outline" size="sm" title="Back to 100 % (Ctrl+0)" disabled={percent === 100} onClick={() => step(0)}>Reset</Button>
    </div>
  )
}
