import { useId } from "react"

import { OVERLAYS, type OverlaySetting, type OverlaySettings } from "./overlays.ts"

export interface OverlayPanelProps {
  settings: OverlaySettings
  onChange: (id: string, setting: OverlaySetting) => void
  /** Items currently drawn per layer, shown beside each toggle. */
  counts?: Readonly<Record<string, number>>
  className?: string
}

/**
 * Overlay toggles. Every overlay starts off. Each row names its source, its
 * age limit and how many items it is drawing; an overlay that needs data the
 * suite does not bundle says so instead of drawing nothing.
 */
export function OverlayPanel({ settings, onChange, counts = {}, className }: OverlayPanelProps) {
  const id = useId()
  return (
    <fieldset className={["flex flex-col gap-2 text-sm", className].filter(Boolean).join(" ")}>
      <legend className="font-semibold">Overlays</legend>
      {OVERLAYS.map((o) => {
        const setting = settings[o.id] ?? { visible: false }
        const box = `${id}-${o.id}`
        const age = `${id}-${o.id}-age`
        return (
          <div key={o.id} className="grid grid-cols-[auto_1fr_auto] items-center gap-x-2">
            <input
              id={box}
              type="checkbox"
              checked={setting.visible}
              onChange={(e) => onChange(o.id, { ...setting, visible: e.currentTarget.checked })}
            />
            <label htmlFor={box}>
              <span className="mr-1 inline-block size-2 rounded-full" style={{ background: o.color }} aria-hidden />
              {o.label} <span className="text-xs text-muted">{o.source}</span>
            </label>
            <span className="text-xs tabular-nums text-muted">
              {setting.visible ? `${counts[o.id] ?? 0} shown` : "off"}
            </span>
            {o.needsData && setting.visible ? (
              <p className="col-span-3 text-xs text-muted" role="note">
                {o.needsData}
              </p>
            ) : null}
            {o.maxAgeMinutes !== undefined ? (
              <label htmlFor={age} className="col-start-2 text-xs text-muted">
                Hide after{" "}
                <input
                  id={age}
                  type="number"
                  min={1}
                  className="w-16 bg-transparent tabular-nums"
                  value={setting.maxAgeMinutes ?? ""}
                  onChange={(e) => {
                    const n = Number(e.currentTarget.value)
                    onChange(o.id, { ...setting, maxAgeMinutes: Number.isFinite(n) && n > 0 ? n : undefined })
                  }}
                />{" "}
                min
              </label>
            ) : null}
          </div>
        )
      })}
    </fieldset>
  )
}
