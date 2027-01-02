import { Button, cn } from "@fathom/ui"
import { useEffect, useMemo, useState } from "react"

import { countText } from "./activitybars.ts"
import type { Backend, HeardDay } from "./api.ts"
import { utcClock } from "./entry.ts"
import { countsAt, DAY_MS, dayName, dayStart, nextNews, oldestDay, PACES, presentAt, stepped, type Pace } from "./playback.ts"

const TICK_MS = 250
/** Rows drawn at once. */
const ROWS = 200
const NONE: HeardDay = { stays: [], cut: false }

/** One day of heard stations, minute by minute. */
export function Playback({ backend, field }: { backend: Pick<Backend, "heardDay">; field: string }) {
  const [date, setDate] = useState(() => dayName(Date.now()))
  const [day, setDay] = useState(NONE)
  const [at, setAt] = useState(() => dayStart(date))
  const [playing, setPlaying] = useState(false)
  const [pace, setPace] = useState<Pace>(15)
  const [band, setBand] = useState("")
  const [problem, setProblem] = useState("")
  const start = dayStart(date)
  const end = Number.isNaN(start) ? 0 : start + DAY_MS - 1
  useEffect(() => {
    if (Number.isNaN(start)) return
    let live = true
    setPlaying(false)
    setProblem("")
    backend.heardDay(start).then((found) => {
      if (!live) return
      setDay(found)
      setAt(Math.max(start, nextNews(found.stays, start - 1) ?? start))
    }, (e) => {
      if (!live) return
      setDay(NONE)
      setProblem(String(e))
    })
    return () => { live = false }
  }, [backend, start])
  useEffect(() => {
    if (!playing) return
    const step = pace * 60_000 * (TICK_MS / 1000)
    const every = setInterval(() => setAt((now) => stepped(day.stays, now, step, end)), TICK_MS)
    return () => clearInterval(every)
  }, [playing, pace, day, end])
  const over = at >= end
  useEffect(() => {
    if (over) setPlaying(false)
  }, [over])
  const counts = useMemo(() => countsAt(day.stays, at), [day, at])
  const shown = useMemo(() => presentAt(day.stays, at, band), [day, at, band])
  const none = day.stays.length === 0
  return (
    <section aria-label="Play back" className="flex flex-col gap-2 text-sm">
      <div className="flex flex-wrap items-center gap-2">
        <input type="date" aria-label="UTC day" className={field} value={date} min={oldestDay(Date.now())} max={dayName(Date.now())} onChange={(e) => e.target.value && setDate(e.target.value)} />
        <Button size="sm" disabled={none} onClick={() => {
          if (over) setAt(nextNews(day.stays, start - 1) ?? start)
          setPlaying(!playing)
        }}>{playing ? "Pause" : "Play"}</Button>
        <select aria-label="Pace" className={field} value={pace} onChange={(e) => setPace(Number(e.target.value) as Pace)}>
          {PACES.map((p) => <option key={p} value={p}>{p} minutes a second</option>)}
        </select>
        <select aria-label="Band" className={field} value={band} onChange={(e) => setBand(e.target.value)}>
          <option value="">All bands</option>
          {[...new Set([...counts.map((c) => c.band), ...(band ? [band] : [])])].map((b) => <option key={b}>{b}</option>)}
        </select>
        <span className="font-mono">{utcClock(new Date(at))} UTC</span>
      </div>
      <input type="range" aria-label="Time of day" className="w-full" min={0} max={1439} disabled={none} value={Math.floor((at - start) / 60_000) || 0}
        aria-valuetext={`${utcClock(new Date(at))} UTC`} onChange={(e) => { setPlaying(false); setAt(start + Number(e.target.value) * 60_000) }} />
      {problem && <p role="alert" className="text-xs text-amber">{problem}</p>}
      {day.cut && <p className="text-xs text-amber">This day has more reports than can be played. The latest ones are missing.</p>}
      {none ? <p className="py-4 text-muted">No heard stations were kept on this day.</p> : (
        <>
          <ul aria-label="Stations on each band" className="flex flex-wrap gap-2 text-xs">
            {counts.map((c) => <li key={c.band} title={countText(c)} className={cn("rounded border border-line px-1", c.band === band && "font-semibold")}>{c.band} <span className="tabular-nums">{c.here + c.others}</span></li>)}
          </ul>
          <div className="h-[40vh] overflow-auto">
            <table aria-label="Stations at that time" className="w-full border-collapse">
              <thead className="sticky top-0 bg-panel text-left text-xs text-muted">
                <tr>{["Call", "MHz", "Mode", "Reported by", "From", "To"].map((h) => <th key={h} scope="col" className="px-2 py-1 font-medium">{h}</th>)}</tr>
              </thead>
              <tbody>
                {shown.slice(0, ROWS).map((s) => (
                  <tr key={`${s.call}-${s.mhz}-${s.source}-${s.reporter}-${s.firstMs}`} className="border-t border-line">
                    <td className="px-2 py-1 font-mono font-medium">{s.call}</td>
                    <td className="px-2 py-1 font-mono">{s.mhz}</td>
                    <td className="px-2 py-1 font-mono">{s.mode}</td>
                    <td className="px-2 py-1 text-xs">{s.reporter} · {s.source}</td>
                    <td className="px-2 py-1 font-mono text-xs">{utcClock(new Date(s.firstMs))}</td>
                    <td className="px-2 py-1 font-mono text-xs">{utcClock(new Date(s.lastMs))}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            {shown.length > ROWS && <p className="py-1 text-xs text-muted">And {shown.length - ROWS} more.</p>}
          </div>
        </>
      )}
      <p className="text-xs text-muted">This is a record. The radio, the entry line and the log are not changed by it.</p>
    </section>
  )
}
