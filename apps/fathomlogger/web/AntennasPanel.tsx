import { Button } from "@fathom/ui"
import { useCallback, useEffect, useState } from "react"

import { signed, theTwo, verdict } from "./antennas.ts"
import type { AntennasView, Backend } from "./api.ts"

/** Say which antenna is in use, and compare two by the reports of others. */
export function AntennasPanel({ backend, field, asks, onChange }: {
  backend: Pick<Backend, "useAntenna" | "compareAntennas" | "forgetAntennas">
  field: string
  /** PSK Reporter is asked every 30 minutes. */
  asks: boolean
  onChange: (name: string | null) => void
}) {
  const [view, setView] = useState<AntennasView | null>(null)
  const [first, setFirst] = useState("")
  const [second, setSecond] = useState("")
  const [name, setName] = useState("")
  const [sure, setSure] = useState(false)
  const [problem, setProblem] = useState("")
  const [a, b] = theTwo(view?.known ?? [], first, second)
  const look = useCallback(() => backend.compareAntennas(a, b).then((found) => {
    setView(found)
    onChange(found.current)
  }, (e) => setProblem(String(e))), [backend, a, b, onChange])
  useEffect(() => {
    void look()
    const every = setInterval(look, 60_000)
    return () => clearInterval(every)
  }, [look])
  const act = (what: Promise<void>) => {
    setProblem("")
    what.then(look, (e) => setProblem(String(e)))
  }
  const current = view?.current ?? null
  const names = view?.known.map(([n]) => n) ?? []
  const choice = (label: string, value: string, set: (v: string) => void) => (
    <label className="flex flex-col gap-1 text-xs text-muted">
      {label}
      <select className={field} value={value} onChange={(e) => set(e.target.value)}>{names.map((n) => <option key={n}>{n}</option>)}</select>
    </label>
  )
  return (
    <div className="flex flex-col gap-4 text-sm">
      <p className="text-xs text-muted">Say which antenna you use, here, each time you change it. This app does not switch antennas. It then pairs the reports of PSK Reporter: the same station, band and mode, on both antennas within 30 minutes. Keep the same power, and change back and forth, because the band changes too.</p>
      {!asks && <p className="text-amber">Turn on “Ask for both every 30 minutes” under Activity, or ask there yourself. Without it no reports come in.</p>}
      <section aria-label="Antenna in use" className="flex flex-col gap-2">
        <h3 className="font-medium" role="status">{current ? `In use: ${current}` : "No antenna is named now"}</h3>
        <div className="flex flex-wrap items-center gap-2">
          {names.map((n) => <Button key={n} size="sm" variant="outline" aria-pressed={n === current} onClick={() => act(backend.useAntenna(n))}>{n}</Button>)}
          {current && <Button size="sm" variant="outline" onClick={() => act(backend.useAntenna(""))}>Clear selection</Button>}
        </div>
        <form className="flex flex-wrap items-center gap-2" onSubmit={(e) => {
          e.preventDefault()
          if (!name.trim()) return
          act(backend.useAntenna(name))
          setName("")
        }}>
          <input className={field} aria-label="Name of another antenna" placeholder="Another, such as Wire" maxLength={40} value={name} onChange={(e) => setName(e.target.value)} />
          <Button size="sm" variant="outline" type="submit" disabled={!name.trim()}>Use it now</Button>
        </form>
      </section>
      {names.length > 1 && (
        <section aria-label="Comparison" className="flex flex-col gap-2">
          <div className="flex flex-wrap items-end gap-3">{choice("Compare", a, setFirst)}{choice("with", b, setSecond)}</div>
          {view!.rows.length ? (
            <div className="overflow-x-auto">
              <table className="text-left text-xs tabular-nums">
                <caption className="mb-1 whitespace-nowrap text-left text-muted">Difference of the two, positive when {a} is stronger. Each station counts once.</caption>
                <thead className="text-muted"><tr>{["Band", "Stations in", "Stations", "Pairs", "Median", "Middle half", ""].map((h) => <th key={h} scope="col" className="pr-4 font-normal">{h}</th>)}</tr></thead>
                <tbody>
                  {view!.rows.map((r) => (
                    <tr key={`${r.band} ${r.continent}`} className={r.continent ? "text-muted" : "border-t border-line"}>
                      <th scope="row" className="pr-4 font-mono font-normal">{r.continent ? "" : r.band}</th>
                      <td className="pr-4">{r.continent ?? "All"}</td><td className="pr-4">{r.stations}</td><td className="pr-4">{r.pairs}</td>
                      <td className="pr-4">{signed(r.median)}</td><td className="whitespace-nowrap pr-4">{signed(r.low)} to {signed(r.high)}</td><td>{verdict(r, a, b)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : <p role="status">No station has reported you on both {a} and {b} within 30 minutes yet.</p>}
        </section>
      )}
      <p className="text-xs text-muted">{view?.known.map(([n, reports]) => `${n}: ${reports} ${reports === 1 ? "report" : "reports"}`).join(", ")}</p>
      {names.length > 0 && (
        <div>
          <Button size="sm" variant="outline" onBlur={() => setSure(false)} onClick={() => {
            if (!sure) return setSure(true)
            setSure(false)
            act(backend.forgetAntennas())
          }}>{sure ? "Delete the antennas and their reports" : "Delete the antennas…"}</Button>
        </div>
      )}
      {problem && <p role="alert" className="text-amber">{problem}</p>}
    </div>
  )
}
