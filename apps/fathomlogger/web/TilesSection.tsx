import { Button, SettingsGroup } from "@fathom/ui"

import { LABELS, moveTile, resizeTile, USUAL_TILES, type Tiles } from "./tiles.ts"

/** Show, hide, order and size the boxes of the entry line. */
export function TilesSection({ tiles, onChange }: { tiles: Tiles; onChange: (next: Tiles) => void }) {
  return (
    <SettingsGroup title="Entry fields">
      <ul className="mb-2 flex flex-col text-sm">
        {tiles.order.map((f, i) => (
          <li key={f} className="flex items-center gap-1">
            <label className="flex flex-1 items-center gap-2">
              <input type="checkbox" disabled={f === "call"} checked={!tiles.hidden.includes(f)} onChange={(e) =>
                onChange({ ...tiles, hidden: e.target.checked ? tiles.hidden.filter((h) => h !== f) : [...tiles.hidden, f] })} />
              {LABELS[f]}
            </label>
            <Button size="sm" variant="ghost" aria-label={`Narrower ${LABELS[f]}`} onClick={() => onChange(resizeTile(tiles, f, -1))}>−</Button>
            <Button size="sm" variant="ghost" aria-label={`Wider ${LABELS[f]}`} onClick={() => onChange(resizeTile(tiles, f, 1))}>+</Button>
            <Button size="sm" variant="ghost" aria-label={`Move ${LABELS[f]} earlier`} disabled={i === 0} onClick={() => onChange(moveTile(tiles, f, -1))}>↑</Button>
            <Button size="sm" variant="ghost" aria-label={`Move ${LABELS[f]} later`} disabled={i === tiles.order.length - 1} onClick={() => onChange(moveTile(tiles, f, 1))}>↓</Button>
          </li>
        ))}
      </ul>
      <Button size="sm" variant="ghost" className="self-start" onClick={() => onChange(USUAL_TILES)}>Reset entry fields</Button>
      <p className="mt-1 text-xs text-muted">Choose the fields and their order. Tab moves through them in this order. A hidden field appears when it holds something that would be logged, or when a contest needs it.</p>
    </SettingsGroup>
  )
}
