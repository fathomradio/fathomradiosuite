import { Button } from "@fathom/ui"
import type { Position } from "./passes.ts"
import type { Candidate, Reach } from "./reach.ts"

const GROUPS: readonly (readonly [Reach, string])[] = [["work", "Workable (uplink and downlink)"], ["hear", "Receive only"], ["unknown", "Unknown"]]

/** Satellites worth a try now, and the ones kept on the map. */
export function ReachList({ list, why, tracked, names, up, now, countdown, onSelect, onTrack }: {
  list: readonly Candidate[]
  /** Why something may be missing. */
  why: readonly string[]
  tracked: readonly number[]
  names: ReadonlyMap<number, string>
  up: ReadonlyMap<number, Position>
  now: number
  countdown: (seconds: number) => string
  onSelect: (id: number) => void
  onTrack: (next: number[]) => void
}) {
  const set = new Set(tracked)
  const toggle = (id: number) => onTrack(set.has(id) ? tracked.filter(t => t !== id) : [...tracked, id])
  const row = (id: number, name: string, detail: string) => (
    <li key={id} className="flex items-center gap-2 py-0.5">
      <input type="checkbox" aria-label={`Show ${name} on the map`} checked={set.has(id)} onChange={() => toggle(id)} />
      <button type="button" className="min-h-6 min-w-0 flex-1 truncate text-left hover:underline" onClick={() => onSelect(id)}>{name}</button>
      <span className="font-mono text-xs text-muted">{detail}</span>
    </li>
  )
  const reachable = list.filter(c => c.reach === "work" || c.reach === "hear")
  const unknown = list.length - reachable.length
  return (
    <details className="max-h-80 shrink-0 overflow-y-auto text-sm">
      <summary>Workable soon ({reachable.length}{unknown > 0 && `, ${unknown} unknown`})</summary>
      <p className="py-1 text-xs text-muted">Satellites that stay up for at least five minutes more or rise within the hour. Check one to keep it on the map all the time.</p>
      {why.length > 0 && <ul role="status" className="py-1 text-xs text-amber">{why.map(w => <li key={w}>{w}</li>)}</ul>}
      {GROUPS.map(([kind, title]) => {
        const group = list.filter(c => c.reach === kind)
        if (!group.length) return null
        const ids = [...new Set(group.map(c => c.pass.satellite))]
        const all = ids.every(id => set.has(id))
        return (
          <section key={kind} aria-label={title} className="py-1">
            <div className="flex items-center justify-between gap-2">
              <h3 className="font-medium">{title} ({group.length})</h3>
              <Button size="sm" variant="ghost" aria-label={`${all ? "Remove from" : "Show on"} the map: ${title}`} onClick={() => onTrack(all ? tracked.filter(t => !ids.includes(t)) : [...new Set([...tracked, ...ids])])}>{all ? "Remove all from map" : "Show all on map"}</Button>
            </div>
            <ul>{group.map(({ pass: p }) => row(p.satellite, p.name, p.start > now ? `rises in ${countdown(p.start - now)}` : `sets in ${countdown(p.end - now)}`))}</ul>
          </section>
        )
      })}
      {tracked.length > 0 && (
        <section aria-label="Kept on the map" className="border-t border-line py-1">
          <div className="flex items-center justify-between gap-2">
            <h3 className="font-medium">Kept on the map ({tracked.length})</h3>
            <Button size="sm" variant="ghost" onClick={() => onTrack([])}>Remove all from map</Button>
          </div>
          <ul>{tracked.map(id => {
            const at = up.get(id)
            return row(id, names.get(id) ?? String(id), !at ? "no orbital data" : at.elevation < 0 ? "below the horizon" : `${Math.round(at.azimuth)}° az ${Math.round(at.elevation)}° el`)
          })}</ul>
        </section>
      )}
    </details>
  )
}
