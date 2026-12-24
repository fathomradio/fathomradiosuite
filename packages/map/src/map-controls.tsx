import { useState, type ReactNode } from "react"

export interface MapControlsProps {
  /** Such as a `DisplayPanel`. */
  children: ReactNode
  onClose: () => void
  className?: string
}

const CLEAREST = 30

/**
 * Controls that lie over the map, so that a change is seen beneath them. How
 * much of the map shows through can be set. Put it beside a `MapView`, inside
 * an element with `position: relative`.
 */
export function MapControls({ children, onClose, className }: MapControlsProps) {
  /** Percent. */
  const [solid, setSolid] = useState(75)
  return (
    <div
      role="group"
      aria-label="Map controls"
      className={`absolute inset-y-2 right-2 z-20 flex w-72 max-w-[calc(100%-1rem)] flex-col gap-2 rounded border border-line p-2 ${className ?? ""}`}
      style={{ background: `color-mix(in srgb, var(--color-panel) ${solid}%, transparent)` }}
      onKeyDown={(e) => {
        if (e.key !== "Escape") return
        e.stopPropagation()
        onClose()
      }}
    >
      <div className="flex items-center gap-2 text-xs">
        <label className="flex flex-1 items-center gap-2">
          See through
          <input type="range" className="min-w-0 flex-1" min={0} max={100 - CLEAREST} step={5} value={100 - solid} onChange={(e) => setSolid(100 - Number(e.currentTarget.value))} />
        </label>
        <button type="button" className="rounded border border-line px-2 py-0.5" onClick={onClose}>Close</button>
      </div>
      <div className="flex min-h-0 flex-col gap-3 overflow-auto">{children}</div>
    </div>
  )
}
