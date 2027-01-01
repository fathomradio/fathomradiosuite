import { RELIEF_STYLES, type ReliefChoice } from "./relief.ts"
import { STREET_STYLES, type StreetChoice } from "./streets.ts"

interface Look<S extends string> {
  style: S
  atNight: boolean
  nightStyle: S
  brightness: number
}

interface PanelProps<C> {
  choice: C
  onChange: (choice: C) => void
  /** Night needs a home. */
  home?: boolean
  className?: string
}
export type StreetPanelProps = PanelProps<StreetChoice>
export type ReliefPanelProps = PanelProps<ReliefChoice>

/** Style, another one for the night, and brightness. */
function LookFields<S extends string>({ of, all, look, home, onChange }: { of: string; all: Record<S, { name: string }>; look: Look<S>; home: boolean; onChange: (part: Partial<Look<S>>) => void }) {
  const styles = (label: string, value: S, change: (style: S) => void) => (
    <select aria-label={label} className="rounded border border-line bg-transparent px-1 py-0.5" value={value} onChange={(e) => change(e.currentTarget.value as S)}>
      {(Object.keys(all) as S[]).map((s) => <option key={s} value={s}>{all[s].name}</option>)}
    </select>
  )
  return (
    <>
      <div className="flex items-center gap-2">Style {styles(`${of} style`, look.style, (style) => onChange({ style }))}</div>
      <div className="flex flex-wrap items-center gap-2">
        <label className="flex items-center gap-2">
          <input type="checkbox" checked={look.atNight} onChange={(e) => onChange({ atNight: e.currentTarget.checked })} />
          Another style while the sun is down
        </label>
        {look.atNight ? styles(`${of} style at night`, look.nightStyle, (nightStyle) => onChange({ nightStyle })) : null}
        {look.atNight && !home ? <span className="text-xs text-muted">Set your grid square first</span> : null}
      </div>
      <label className="flex items-center gap-2">
        Brightness
        <input type="range" min={0.3} max={1.5} step={0.05} value={look.brightness} onChange={(e) => onChange({ brightness: Number(e.currentTarget.value) })} />
      </label>
    </>
  )
}

const column = (className: string | undefined) => ["flex flex-col gap-1 text-sm", className].filter(Boolean).join(" ")

/** How the street map looks. The switch that turns it on is the app's, since the app says where tiles come from. */
export function StreetPanel({ choice, onChange, home = false, className }: StreetPanelProps) {
  return (
    <div className={column(className)}>
      <LookFields of="Street map" all={STREET_STYLES} look={choice} home={home} onChange={(part) => onChange({ ...choice, ...part })} />
      <label className="flex items-center gap-2">
        <input type="checkbox" checked={choice.names} onChange={(e) => onChange({ ...choice, names: e.currentTarget.checked })} />
        Names of places
      </label>
    </div>
  )
}

/** How relief and the picture from space look. */
export function ReliefPanel({ choice, onChange, home = false, className }: ReliefPanelProps) {
  return (
    <div className={column(className)}>
      <LookFields of="Background" all={RELIEF_STYLES} look={choice} home={home} onChange={(part) => onChange({ ...choice, ...part })} />
    </div>
  )
}
