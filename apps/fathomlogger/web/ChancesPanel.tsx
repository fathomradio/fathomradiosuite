import { useEffect, useState } from "react"

import type { Backend, ChancesView, Days } from "./api.ts"
import { basisText, cellText, percent, toTry, whyBand } from "./chances.ts"

/** Shade of a cell: how often of the days on the band. The number of days is in its title. */
const shade = (d: Days) => (d.active === 0 ? undefined : { backgroundColor: `color-mix(in srgb, var(--color-foam) ${Math.round(8 + (82 * d.worked) / d.active)}%, transparent)` })

/** Which band to try for a place, from the log and the kept reports. */
export function ChancesPanel({ backend, field, call }: {
  backend: Pick<Backend, "bestBands">
  field: string
  /** The call in the entry line, to begin with. */
  call: string
}) {
  const [to, setTo] = useState(call)
  const [season, setSeason] = useState(true)
  const [view, setView] = useState<ChancesView | null>(null)
  const [problem, setProblem] = useState("")
  const place = to.trim()
  useEffect(() => {
    setProblem("")
    if (!place) return setView(null)
    let live = true
    const look = () => backend.bestBands(place, season).then((found) => {
      if (!live) return
      setView(found)
      setProblem("")
    }, (e) => {
      if (!live) return
      setView(null)
      setProblem(String(e))
    })
    const soon = setTimeout(look, 300)
    const every = setInterval(look, 60_000)
    return () => {
      live = false
      clearTimeout(soon)
      clearInterval(every)
    }
  }, [backend, place, season])
  const best = view ? toTry(view) : []
  const years = view?.years.slice(0, 12) ?? []
  const bands = view?.bands.map((b) => b.band) ?? []
  return (
    <div className="flex flex-col gap-4 text-sm">
      <div className="flex flex-wrap items-end gap-3">
        <label className="flex flex-col gap-1 text-xs text-muted">
          To
          <input className={`${field} w-56`} autoFocus value={to} maxLength={40} placeholder="A call, a country, EU or a grid" onChange={(e) => setTo(e.target.value)} />
        </label>
        <label className="flex items-center gap-2"><input type="checkbox" checked={season} onChange={(e) => setSeason(e.target.checked)} />Only this time of the year, 45 days before and after</label>
      </div>
      <p className="text-xs text-muted">This is what happened before, not a forecast. It counts the days in your log and the reports of the last 24 hours that this app keeps. Nothing is sent or asked for.</p>
      {problem && <p role="alert" className="text-amber">{problem}</p>}
      {view && (
        <>
          <section aria-label="Bands to try now">
            <h3 className="mb-1 font-medium">{view.place}, now</h3>
            {best.length ? (
              <ol className="flex flex-col gap-1">
                {best.map((b) => (
                  <li key={b.band}><strong className="font-mono">{b.band}</strong> <span className="text-muted">{whyBand(b, view.hour).join(". ")}.</span></li>
                ))}
              </ol>
            ) : (
              <p role="status">{view.there ? "No band stands out at this hour. The table shows the hours that worked." : `Your log and the reports have no contacts with ${view.place}${season ? " at this time of the year" : ""}.`}</p>
            )}
          </section>
          {bands.length > 0 && (
            <div className="overflow-x-auto">
              <table aria-label={`Days with ${view.place} by band and UTC hour, in percent`} className="text-center text-xs tabular-nums">
                <caption className="mb-1 whitespace-nowrap text-left text-muted">Of the days you were on the band at that UTC hour, the percent on which you worked {view.place}</caption>
                <thead><tr><th scope="col" className="pr-2 text-left font-normal text-muted">UTC</th>{Array.from({ length: 24 }, (_, h) => <th key={h} scope="col" className={h === view.hour ? "font-semibold" : "font-normal text-muted"}>{String(h).padStart(2, "0")}</th>)}</tr></thead>
                <tbody>
                  {view.bands.map((b) => (
                    <tr key={b.band}>
                      <th scope="row" className="pr-2 text-left font-mono font-normal">{b.band}</th>
                      {b.hours.map((d, h) => <td key={h} title={cellText(b.band, h, d)} className={`h-6 w-7 min-w-7 border border-line ${h === view.hour ? "outline outline-1 outline-amber" : ""}`} style={shade(d)}>{d.worked ? percent(d) : ""}</td>)}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {years.length > 0 && bands.length > 0 && (
            <div className="overflow-x-auto">
              <table aria-label={`Days with ${view.place} by year`} className="text-xs tabular-nums">
                <caption className="mb-1 whitespace-nowrap text-left text-muted">Year by year{season ? ", at this time of the year" : ""}: days with {view.place} of the days on the band</caption>
                <thead><tr><th scope="col" className="pr-3 text-left font-normal text-muted">Band</th>{years.map((y) => <th key={y.year} scope="col" className="px-2 text-right font-normal text-muted">{y.year}</th>)}</tr></thead>
                <tbody>
                  {bands.map((band) => (
                    <tr key={band} className="border-t border-line">
                      <th scope="row" className="pr-3 text-left font-mono font-normal">{band}</th>
                      {years.map((y) => {
                        const d = y.bands[band]
                        return <td key={y.year} className="px-2 text-right">{d ? <>{percent(d)}% <span className="text-muted">{d.worked}/{d.active}</span></> : "–"}</td>
                      })}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          <p className="text-xs text-muted">{basisText(view)}</p>
        </>
      )}
    </div>
  )
}
