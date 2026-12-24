import { isThemeName, THEME_GROUPS, themeLabel } from "@fathom/theme/names"
import { Button, readUnits } from "@fathom/ui"
import { COLORS, DASHES, DEFAULT_LINES, LINES, MAX_TRACK, MAX_WIDTH, type Color, type Dash, type Line, type LineId } from "./lines.ts"
import { DEFAULTS, type Settings } from "./settings.ts"
import { DEFAULT_PANELS, DEFAULT_ROWS, LOOKS, moveRow, PANELS, rowName, type Look, type Panels, type Row } from "./layout.ts"

/** What the page shows, and how the readings of the satellite are arranged. */
export function Arrange({ settings, field, onChange }: {
  settings: Settings
  field: string
  onChange: (next: Partial<Settings>) => void
}) {
  const { rows, panels, lines } = settings
  const onRows = (next: Row[]) => onChange({ rows: next })
  const onPanels = (next: Panels) => onChange({ panels: next })
  const line = (id: LineId, to: Partial<Line>) => onChange({ lines: { ...lines, [id]: { ...lines[id], ...to } } })
  const minutes = (key: "trackBefore" | "trackAfter", label: string) => (
    <label className="flex flex-col gap-1 text-xs text-muted">{label}
      <input type="number" className={`${field} w-20`} min={0} max={MAX_TRACK} value={settings[key]} onChange={e => {
        const v = e.target.valueAsNumber
        if (v >= 0 && v <= MAX_TRACK) onChange({ [key]: v })
      }} />
    </label>
  )
  const change = (row: Row, to: Partial<Row>) => onRows(rows.map(r => r === row ? { ...r, ...to } : r))
  return (
    <details className="max-h-80 shrink-0 overflow-y-auto text-sm">
      <summary>What to show</summary>
      <div className="flex flex-wrap gap-2 py-1">
        <label className="flex flex-col gap-1 text-xs text-muted">Theme
          <select className={field} value={settings.theme} onChange={e => { if (isThemeName(e.target.value)) onChange({ theme: e.target.value }) }}>
            {THEME_GROUPS.map(g => (
              <optgroup key={g.label} label={g.label}>{g.themes.map(t => <option key={t} value={t}>{themeLabel(t)}</option>)}</optgroup>
            ))}
          </select>
        </label>
        <label className="flex flex-col gap-1 text-xs text-muted">Distances
          <select className={field} value={settings.units} onChange={e => onChange({ units: readUnits(e.target.value) })}>
            <option value="metric">Kilometres</option>
            <option value="imperial">Miles</option>
          </select>
        </label>
      </div>
      <fieldset className="py-1">
        <legend className="text-xs text-muted">Charts</legend>
        {PANELS.map(([id, name]) => (
          <label key={id} className="flex items-center gap-1 py-0.5">
            <input type="checkbox" checked={panels[id]} onChange={e => onPanels({ ...panels, [id]: e.target.checked })} /> {name}
          </label>
        ))}
      </fieldset>
      <fieldset className="py-1">
        <legend className="text-xs text-muted">Ground track, minutes</legend>
        <div className="flex gap-2">{minutes("trackBefore", "Before now")}{minutes("trackAfter", "After now")}</div>
      </fieldset>
      {LINES.map(([id, name]) => (
        <fieldset key={id} className="py-1">
          <legend className="text-xs text-muted">{name}</legend>
          <div className="flex flex-wrap items-center gap-1">
            <select className={field} aria-label={`${name}, color`} value={lines[id].color} onChange={e => line(id, { color: e.target.value as Color })}>
              {COLORS.map(([c, label]) => <option key={c} value={c}>{label}</option>)}
            </select>
            <select className={field} aria-label={`${name}, line`} value={lines[id].dash} onChange={e => line(id, { dash: e.target.value as Dash })}>
              {DASHES.map(([d, label]) => <option key={d} value={d}>{label}</option>)}
            </select>
            <label className="flex items-center gap-1 text-xs text-muted">Width
              <input type="number" className={`${field} w-16`} min={0.5} max={MAX_WIDTH} step={0.5} value={lines[id].width} onChange={e => {
                const v = e.target.valueAsNumber
                if (v >= 0.5 && v <= MAX_WIDTH) line(id, { width: v })
              }} />
            </label>
            <label className="flex items-center gap-1 text-xs text-muted">Opacity
              <input type="range" className="w-20" min={0} max={1} step={0.1} value={lines[id].opacity} onChange={e => line(id, { opacity: e.target.valueAsNumber })} />
            </label>
          </div>
        </fieldset>
      ))}
      <p className="text-xs text-muted">Readings</p>
      <ul aria-label="Readings in order">
        {rows.map((row, i) => (
          <li key={row.id} className="flex items-center gap-1 py-0.5">
            <label className="flex min-w-0 flex-1 items-center gap-1">
              <input type="checkbox" checked={row.shown} onChange={e => change(row, { shown: e.target.checked })} /> {rowName(row.id)}
            </label>
            <select className={field} aria-label={`${rowName(row.id)} looks`} value={row.look} onChange={e => change(row, { look: e.target.value as Look })}>
              {LOOKS.map(([look, name]) => <option key={look} value={look}>{name}</option>)}
            </select>
            <Button size="sm" variant="ghost" aria-label={`Move ${rowName(row.id)} up`} disabled={i === 0} onClick={() => onRows(moveRow(rows, row.id, -1))}>↑</Button>
            <Button size="sm" variant="ghost" aria-label={`Move ${rowName(row.id)} down`} disabled={i === rows.length - 1} onClick={() => onRows(moveRow(rows, row.id, 1))}>↓</Button>
          </li>
        ))}
      </ul>
      <Button size="sm" variant="ghost" onClick={() => onChange({ rows: DEFAULT_ROWS, panels: DEFAULT_PANELS, lines: DEFAULT_LINES, trackBefore: DEFAULTS.trackBefore, trackAfter: DEFAULTS.trackAfter })}>Show as at first</Button>
    </details>
  )
}
