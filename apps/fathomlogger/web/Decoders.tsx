import { Button } from "@fathom/ui"
import { useState } from "react"

import type { Decoder } from "./bus.ts"
import { ageText, doing, dtText, sessionTotals, type Heard, type Session } from "./decodes.ts"

import { formatFrequency, utcClock } from "./entry.ts"

/** Each decoder program and what it does now. One can be left out of the list. */
export function DecoderStrip({ decoders, off, onOff, followed, follow, onFollow }: {
  decoders: Decoder[]
  off: string[]
  onOff: (off: string[]) => void
  /** The program whose dial is used now, or null. */
  followed: string | null
  follow: boolean
  onFollow: (on: boolean) => void
}) {
  if (!decoders.length) return null
  return (
    <ul aria-label="Decoders" className="border-b border-line px-2 py-1 text-xs">
      {decoders.map((d) => (
        <li key={d.program} className="flex items-center gap-2">
          <label className="flex items-center gap-1" title="Show the stations it heard">
            <input type="checkbox" checked={!off.includes(d.program)} onChange={(e) => onOff(e.target.checked ? off.filter((o) => o !== d.program) : [...off, d.program])} />
            {d.program}
          </label>
          <span className="font-mono text-muted">{d.dialHz > 0 && formatFrequency(d.dialHz)} {d.mode}</span>
          <span className={d.transmitting ? "min-w-0 truncate font-medium text-amber" : "min-w-0 truncate"}>{doing(d)}</span>
          {d.program === followed && <span className="ml-auto shrink-0 text-muted">followed</span>}
        </li>
      ))}
      <li>
        <label className="flex items-center gap-1" title="With no radio open, the entry line takes its frequency and mode, and working a spot asks it first">
          <input type="checkbox" checked={follow} onChange={(e) => onFollow(e.target.checked)} />
          Follow the one that transmits
        </label>
      </li>
    </ul>
  )
}

const cell = "px-2 py-1"

/** Every station decoded since the window opened. It is not the log, and clearing it leaves the log alone. */
export function SessionPanel({ session, place, field, onClear, onCall }: {
  session: Session
  place: (call: string) => { entity: string | null; zone: number | null; known: boolean; dupe: boolean } | undefined
  field: string
  onClear: () => void
  onCall: (call: string) => void
}) {
  const [find, setFind] = useState("")
  const [open, setOpen] = useState<string | null>(null)
  const word = find.trim().toUpperCase()
  const now = Date.now()
  const all = [...session.values()].reverse()
  const wanted = (h: Heard) => !word || h.call.includes(word) || h.grids.some((g) => g.startsWith(word)) || h.bands.includes(word) || (place(h.call)?.entity ?? "").toUpperCase().includes(word)
  const rows = all.filter(wanted)
  return (
    <div className="flex min-h-0 flex-col gap-2 text-sm">
      <p role="status">{sessionTotals(rows, place)}</p>
      <div className="flex items-center gap-2">
        <input aria-label="Find a call, grid, band or entity" placeholder="Find a call, grid, band or entity" className={field} value={find} onChange={(e) => setFind(e.target.value)} />
        <Button size="sm" variant="ghost" className="ml-auto" disabled={!all.length} onClick={onClear}>Clear this list</Button>
      </div>
      <div className="max-h-[60vh] overflow-auto">
        <table aria-label="Stations decoded" className="w-full border-collapse text-left text-xs">
          <thead><tr className="border-b border-line text-muted">{["Call", "Entity", "CQ zone", "Grid", "Bands", "Times", "Best dB", "First", "Last", "Log"].map((h) => <th key={h} className={`${cell} font-medium`}>{h}</th>)}</tr></thead>
          <tbody>
            {rows.slice(0, 300).map((h) => {
              const p = place(h.call)
              return [
                <tr key={h.call} className="border-b border-line">
                  <td className={cell}><button type="button" className="font-mono font-medium" aria-expanded={open === h.call} onClick={() => setOpen(open === h.call ? null : h.call)}>{h.call}</button></td>
                  <td className={cell}>{p?.entity}</td>
                  <td className={cell}>{p?.zone}</td>
                  <td className={`${cell} font-mono`}>{h.grids.join(" ")}</td>
                  <td className={`${cell} font-mono`}>{h.bands.join(" ")}</td>
                  <td className={cell}>{h.count}</td>
                  <td className={cell}>{h.bestDb}</td>
                  <td className={`${cell} font-mono`}>{utcClock(new Date(h.firstMs))}</td>
                  <td className={`${cell} whitespace-nowrap`}>{ageText(h.lastMs, now)} ago</td>
                  <td className={cell}>{p?.dupe ? "worked here" : p?.known ? "in the log" : "new"}</td>
                </tr>,
                open === h.call && (
                  <tr key={`${h.call} open`} className="border-b border-line">
                    <td colSpan={10} className={cell}>
                      <ul aria-label={`Messages from ${h.call}`} className="font-mono">
                        {h.last.map((d) => <li key={d.id}>{utcClock(new Date(d.utcMs))} {String(d.snr).padStart(3, " ")} dB {dtText(d.dtMs)} s {formatFrequency(d.freqHz)} {d.mode} {d.message}</li>)}
                      </ul>
                      <Button size="sm" variant="ghost" onClick={() => onCall(h.call)}>Contacts with {h.call}</Button>
                    </td>
                  </tr>
                ),
              ]
            })}
          </tbody>
        </table>
        {rows.length > 300 && <p className="p-2 text-muted">The 300 heard last are shown. Find narrows the list.</p>}
      </div>
      <p className="text-xs text-muted">Heard since this window opened. It ends with the window. The log is another list, and clearing this one leaves it alone.</p>
    </div>
  )
}
