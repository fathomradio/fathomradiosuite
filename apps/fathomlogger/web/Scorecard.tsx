import { useContext, useEffect, useState } from "react"
import { Button } from "@fathom/ui"
import type { Backend, QslSource, Reach, ScorecardView, TallyRow } from "./api.ts"
import { best, reachText } from "./scorecard.ts"
import { UnitsContext } from "./units.ts"

const CELL = "py-1 pr-6"

/** Contacts, stations and distances for the log, by band and by mode group. */
export function Scorecard({ backend, sources, logged, report, onContact }: {
  backend: Backend
  sources: QslSource[]
  logged: number
  report: (problem: string) => void
  onContact: (id: number) => void
}) {
  const units = useContext(UnitsContext)
  const [card, setCard] = useState<ScorecardView | null>(null)
  useEffect(() => {
    let live = true
    backend.scorecard(sources).then(
      (c) => live && setCard(c),
      (e) => live && report(String(e)),
    )
    return () => {
      live = false
    }
  }, [backend, sources, logged, report])
  if (!card) return <p className="text-muted">Counting…</p>
  if (!card.total.contacts) return <p className="text-muted">No contacts yet.</p>
  const reach = (r: Reach | null) => {
    if (!r) return ""
    const id = r.contact
    return id === null ? reachText(r, units) : (
      <Button size="sm" variant="ghost" title="Show this contact" onClick={() => onContact(id)}>{reachText(r, units)}</Button>
    )
  }
  const tops = [["band", best(card.bands)], ["mode", best(card.modes)]] as const
  const row = (r: TallyRow) => (
    <tr key={r.name} className="border-t border-line">
      <th scope="row" className={`${CELL} text-left font-normal`}>{r.name}</th>
      <td className={CELL}>{r.contacts}</td>
      <td className={CELL}>{r.confirmed}</td>
      <td className={CELL}>{r.stations}</td>
      <td className={CELL}>{reach(r.farthest)}</td>
      <td className={CELL}>{reach(r.nearest)}</td>
    </tr>
  )
  return (
    <>
      <p>
        {tops.map(([what, top]) => top && <span key={what} className="mr-4">Best {what}: <strong>{top.name}</strong>, {top.contacts} of {card.total.contacts}</span>)}
      </p>
      <div className="max-h-96 overflow-auto">
        <table aria-label="Scorecard" className="tabular-nums whitespace-nowrap">
          <thead className="text-left text-xs text-muted">
            <tr>
              {["", "Contacts", "Confirmed", "Stations", "Farthest", "Nearest"].map((h) => (
                <th key={h} scope="col" className={`${CELL} font-medium`}>{h || <span className="sr-only">Band or mode</span>}</th>
              ))}
            </tr>
          </thead>
          {[[card.total], card.bands, card.modes].map((rows, i) => (
            <tbody key={i} className={i ? "border-t-2 border-line" : ""}>{rows.map(row)}</tbody>
          ))}
        </table>
      </div>
      <p className="text-xs text-muted">
        {card.total.measured} of {card.total.contacts} contacts have both grids.
      </p>
    </>
  )
}
