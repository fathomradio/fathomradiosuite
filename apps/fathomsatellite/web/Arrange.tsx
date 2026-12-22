import { Button } from "@fathom/ui"
import { DEFAULT_PANELS, DEFAULT_ROWS, LOOKS, moveRow, PANELS, rowName, type Look, type Panels, type Row } from "./layout.ts"

/** What the page shows, and how the readings of the satellite are arranged. */
export function Arrange({ rows, panels, field, onRows, onPanels }: {
  rows: readonly Row[]
  panels: Panels
  field: string
  onRows: (next: Row[]) => void
  onPanels: (next: Panels) => void
}) {
  const change = (row: Row, to: Partial<Row>) => onRows(rows.map(r => r === row ? { ...r, ...to } : r))
  return (
    <details className="max-h-80 shrink-0 overflow-y-auto text-sm">
      <summary>What to show</summary>
      <fieldset className="py-1">
        <legend className="text-xs text-muted">Charts</legend>
        {PANELS.map(([id, name]) => (
          <label key={id} className="flex items-center gap-1 py-0.5">
            <input type="checkbox" checked={panels[id]} onChange={e => onPanels({ ...panels, [id]: e.target.checked })} /> {name}
          </label>
        ))}
      </fieldset>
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
      <Button size="sm" variant="ghost" onClick={() => { onRows(DEFAULT_ROWS); onPanels(DEFAULT_PANELS) }}>Show as at first</Button>
    </details>
  )
}
