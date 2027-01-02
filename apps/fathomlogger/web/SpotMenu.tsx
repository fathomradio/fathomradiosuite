import { cn } from "@fathom/ui"
import { useEffect, useRef } from "react"

import type { SpotAction } from "./spotview.ts"

const HIGH = 30

/** What can be done with a spot, where the pointer is. */
export function SpotMenu({ call, actions, x, y, onChoose, onClose }: {
  call: string
  actions: SpotAction[]
  x: number
  y: number
  onChoose: (action: SpotAction) => void
  onClose: () => void
}) {
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null
    ref.current?.querySelector<HTMLElement>("button")?.focus()
    return () => before?.focus()
  }, [])
  const step = (by: number) => {
    const items = [...(ref.current?.querySelectorAll<HTMLElement>("button") ?? [])]
    const at = items.indexOf(document.activeElement as HTMLElement)
    items[(at + by + items.length) % items.length]?.focus()
  }
  return (
    <div className="fixed inset-0 z-20" onClick={onClose} onContextMenu={(e) => { e.preventDefault(); onClose() }}>
      <div
        ref={ref}
        role="menu"
        aria-label={`Actions for ${call}`}
        style={{ left: Math.max(4, Math.min(x, window.innerWidth - 300)), top: Math.max(4, Math.min(y, window.innerHeight - actions.length * HIGH - 12)) }}
        onClick={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          // The window's own keys wait until the menu closes.
          e.stopPropagation()
          if (e.key === "Escape" || e.key === "Tab") onClose()
          else if (e.key === "Home") ref.current?.querySelector("button")?.focus()
          else if (e.key === "End") ref.current?.querySelector<HTMLButtonElement>("button:last-child")?.focus()
          else if (e.key === "ArrowDown") step(1)
          else if (e.key === "ArrowUp") step(-1)
          else return
          e.preventDefault()
        }}
        className="absolute max-h-[calc(100vh-8px)] w-72 max-w-[calc(100vw-8px)] overflow-auto rounded border border-line bg-panel py-1 text-sm shadow-lg"
      >
        {actions.map((a, i) => (
          <button key={i} type="button" role="menuitem" tabIndex={-1} style={{ height: HIGH }}
            className={cn("block w-full truncate px-3 text-left hover:bg-wash focus:bg-wash", a.kind === "tune" && "border-b border-line")}
            onClick={() => { onClose(); onChoose(a) }}>{a.label}</button>
        ))}
      </div>
    </div>
  )
}
