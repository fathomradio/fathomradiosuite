import { distanceText } from "@fathom/ui/units"
import { useContext, useEffect, useState } from "react"

import type { Backend, NearView } from "./api.ts"
import { isSummit, placeHistory, RADII, withPlace } from "./near.ts"
import { ownRefs } from "./outings.ts"
import { UnitsContext } from "./units.ts"

const FOUND = { "": "Parks and summits", parks: "Parks", summits: "Summits" } as const

/** The listed parks and summits around a grid, and which of them the operator is at. */
export function NearPanel({ backend, field, grid, from, myRef, onMyRef }: {
  backend: Backend
  field: string
  /** Where to start: by GPS, or from the profile. */
  grid: string
  from: string
  myRef: string
  onMyRef: (refs: string) => void
}) {
  const units = useContext(UnitsContext)
  const [at, setAt] = useState(grid)
  const [km, setKm] = useState(50)
  const [kind, setKind] = useState<keyof typeof FOUND>("")
  const [found, setFound] = useState<NearView | null>(null)
  const [problem, setProblem] = useState("")
  const place = at.trim()
  useEffect(() => {
    setFound(null)
    setProblem("")
    if (!/^[A-R]{2}\d{2}([A-X]{2})?$/i.test(place)) return
    let live = true
    backend.nearPlaces(place, km).then(
      (view) => live && setFound(view),
      (e) => live && setProblem(String(e)),
    )
    return () => {
      live = false
    }
  }, [backend, place, km])
  const mine = ownRefs(myRef)
  const rows = (found?.rows ?? []).filter((p) => !kind || (kind === "summits") === isSummit(p.reference))
  return (
    <div className="flex flex-col gap-3 text-sm">
      <div className="flex flex-wrap items-end gap-3">
        <label className="flex flex-col gap-1 text-xs text-muted">
          Around the grid
          <input className={`${field} w-28`} value={at} onChange={(e) => setAt(e.target.value)} />
        </label>
        <label className="flex flex-col gap-1 text-xs text-muted">
          Within
          <select className={field} value={km} onChange={(e) => setKm(Number(e.target.value))}>
            {RADII.map((r) => <option key={r} value={r}>{distanceText(r, units)}</option>)}
          </select>
        </label>
        <label className="flex flex-col gap-1 text-xs text-muted">
          Show
          <select className={field} value={kind} onChange={(e) => setKind(e.target.value as keyof typeof FOUND)}>
            {Object.entries(FOUND).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </select>
        </label>
        <p className="text-xs text-muted">{grid && place === grid ? from : ""}</p>
      </div>
      <p className="text-xs text-muted">Distances are from the middle of the grid to the one point each list gives, so a large park can be nearer than it says. Whether you are inside a park, or in two at once, is for its own map to say.</p>
      {problem && <p role="alert" className="text-amber">{problem}</p>}
      {found && !found.rows.length && <p role="status">Nothing in the lists here. Settings fetches the lists of parks and summits, and has them for use without the internet.</p>}
      {rows.length > 0 && (
        <div className="max-h-[50vh] overflow-auto">
          <table aria-label="Places near you" className="w-full text-left">
            <thead className="text-xs text-muted">
              <tr>{["I am here", "Distance", "Place", "Area", "Your log"].map((h) => <th key={h} className="px-1 font-normal">{h}</th>)}</tr>
            </thead>
            <tbody>
              {rows.map((p) => (
                <tr key={p.reference}>
                  <td className="px-1"><input type="checkbox" aria-label={`I am at ${p.reference}`} checked={mine.includes(p.reference)} onChange={(e) => onMyRef(withPlace(myRef, p.reference, e.target.checked))} /></td>
                  <td className="whitespace-nowrap px-1 font-mono">{distanceText(p.km, units)}</td>
                  <td className="px-1"><span className="font-mono">{p.reference}</span> {p.name}{p.points !== null && <span className="text-xs text-muted"> {p.points} points</span>}</td>
                  <td className="px-1 text-xs">{p.area}</td>
                  <td className="px-1 text-xs text-muted">{placeHistory(p)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {found?.more && <p className="text-xs text-muted">There are more. Choose a shorter distance.</p>}
    </div>
  )
}
