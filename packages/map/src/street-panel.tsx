import { STREET_STYLES, type StreetChoice, type StreetStyle } from "./streets.ts"

export interface StreetPanelProps {
  choice: StreetChoice
  onChange: (choice: StreetChoice) => void
  /** Night needs a home. */
  home?: boolean
  className?: string
}

/** How the street map looks. The switch that turns it on is the app's, since the app says where tiles come from. */
export function StreetPanel({ choice, onChange, home = false, className }: StreetPanelProps) {
  const set = (part: Partial<StreetChoice>) => onChange({ ...choice, ...part })
  const styles = (label: string, value: StreetStyle, change: (style: StreetStyle) => void) => (
    <select aria-label={label} className="rounded border border-line bg-transparent px-1 py-0.5" value={value} onChange={(e) => change(e.currentTarget.value as StreetStyle)}>
      {(Object.keys(STREET_STYLES) as StreetStyle[]).map((s) => <option key={s} value={s}>{STREET_STYLES[s].name}</option>)}
    </select>
  )
  return (
    <div className={["flex flex-col gap-1 text-sm", className].filter(Boolean).join(" ")}>
      <div className="flex items-center gap-2">Style {styles("Street map style", choice.style, (style) => set({ style }))}</div>
      <div className="flex flex-wrap items-center gap-2">
        <label className="flex items-center gap-2">
          <input type="checkbox" checked={choice.atNight} onChange={(e) => set({ atNight: e.currentTarget.checked })} />
          Another style while the sun is down
        </label>
        {choice.atNight ? styles("Street map style at night", choice.nightStyle, (nightStyle) => set({ nightStyle })) : null}
        {choice.atNight && !home ? <span className="text-xs text-muted">Set your grid square first</span> : null}
      </div>
      <label className="flex items-center gap-2">
        Brightness
        <input type="range" min={0.3} max={1.5} step={0.05} value={choice.brightness} onChange={(e) => set({ brightness: Number(e.currentTarget.value) })} />
      </label>
      <label className="flex items-center gap-2">
        <input type="checkbox" checked={choice.names} onChange={(e) => set({ names: e.currentTarget.checked })} />
        Names of places
      </label>
    </div>
  )
}
