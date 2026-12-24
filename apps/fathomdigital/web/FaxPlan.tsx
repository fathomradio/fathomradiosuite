import { useEffect, useMemo, useRef, useState } from "react"
import { Button, cn } from "@fathom/ui"
import type { LatLon } from "@fathom/map/geo"

import type { Backend, RadioView } from "./api.ts"
import type { Chart } from "./charts.ts"
import { isOpen } from "./charts.ts"
import { FAX_STATIONS, LIST_DATE } from "./faxes.ts"
import { BELOW_HZ, coming, follow, FRESH, ways, type Follow } from "./faxplan.ts"
import { FIELD } from "./Layer.tsx"

const clock = (ms: number) => new Date(ms).toISOString().slice(11, 16)
const khz = (hz: number) => `${Number((hz / 1000).toFixed(1))} kHz`
const CHANCE = { good: "good chance", fair: "fair chance", poor: "poor chance" }

/** The weather charts to come, and tuning the radio for the chosen ones. It stays here while the list is closed, so the plan goes on. */
export function FaxPlan({ open, picks, onPicks, here, radio, running, newest, backend, now }: {
  open: boolean
  picks: string[]
  onPicks: (picks: string[]) => void
  here: LatLon | undefined
  /** The station's radio, when it is followed and answers. */
  radio: RadioView | null
  /** Audio from a radio arrives. */
  running: boolean
  newest: Chart | undefined
  backend: Pick<Backend, "tune">
  now: number
}) {
  const [plan, setPlan] = useState<Follow | null>(null)
  const [station, setStation] = useState("")
  const [last, setLast] = useState<Follow | null>(null)
  const state = useRef(plan)
  const look = useRef({ picks, here, radio, newest, running })
  look.current = { picks, here, radio, newest, running }
  const going = plan !== null
  useEffect(() => {
    if (!going) return
    const timer = setInterval(() => {
      const { picks, here, radio, newest, running } = look.current
      if (!state.current) return
      const { next, tune } = follow(state.current, {
        ms: Date.now(), picks, here, dialHz: radio && running ? radio.hz : null, chart: newest ? { atMs: newest.atMs, open: isOpen(newest) } : null,
      })
      if (next === state.current) return
      state.current = next.ended ? null : next
      setPlan(state.current)
      setLast(next)
      if (tune !== null) backend.tune(tune, "USB").catch(() => {})
    }, 1000)
    return () => clearInterval(timer)
  }, [going, backend])
  const start = (next: Follow | null) => {
    state.current = next
    setPlan(next)
    setLast(next ?? (last && { ...last, ended: "Stopped" }))
  }
  // The list changes by the minute.
  const minute = Math.floor(now / 60_000) * 60_000
  const all = useMemo(() => coming(minute), [minute])
  const next = all.find((c) => picks.includes(c.id))
  const best = next && ways(next.station, here, next.startMs, plan?.failed)[0]
  const job = plan?.job
  const status = job
    ? `${job.began ? "Receiving" : "Waiting for"} ${job.chart.station.name} ${job.chart.title}, ${clock(job.chart.startMs)} UTC on ${khz(job.hz)}`
    : plan && !(radio && running) ? "The plan waits for the radio and for audio"
      : plan && next && best ? `Next: ${next.station.name} ${next.title}, ${clock(next.startMs)} UTC on ${khz(best.hz)}`
        : plan ? "Nothing is chosen" : last?.ended ?? null
  const rows = all.filter((c) => (station === "*" ? picks.includes(c.id) : !station || c.station.call === station))
  return (
    <>
      {status && <p role="status" className="text-xs">{status}</p>}
      {open && (
        <div className="flex min-h-60 flex-1 flex-col gap-2">
          <div className="flex flex-wrap items-center gap-1">
            <Button size="sm" variant="outline" disabled={!plan && (!radio || !running || !picks.length)} onClick={() => start(plan ? null : FRESH)}>{plan ? "Stop the plan" : "Follow the plan"}</Button>
            <select aria-label="Station" className={cn(FIELD, "ml-auto")} value={station} onChange={(e) => setStation(e.target.value)}>
              <option value="">All stations</option>
              <option value="*">Chosen charts ({picks.length})</option>
              {FAX_STATIONS.map((s) => <option key={s.call} value={s.call}>{s.name} {s.call}</option>)}
            </select>
          </div>
          <p className="text-muted">
            {plan ? "The radio is tuned half a minute before each chosen chart. Tune it yourself, or choose another mode, and the plan stops."
              : !radio ? "Turn on the radio under Frequency to follow a plan." : !running ? "Listen to the radio to follow a plan." : picks.length ? "Following the plan tunes the radio for the chosen charts." : "Choose charts to follow."}
          </p>
          <ul aria-label="Charts to come" className="min-h-0 flex-1 overflow-y-auto border border-line">
            {rows.map((c) => {
              const way = ways(c.station, here, c.startMs, plan?.failed)[0]
              return (
                <li key={c.id}>
                  <label className="flex items-baseline gap-2 px-2 py-1 hover:bg-raised">
                    <input type="checkbox" checked={picks.includes(c.id)} onChange={(e) => onPicks(e.target.checked ? [...picks, c.id] : picks.filter((id) => id !== c.id))} />
                    <span className="font-mono">{clock(c.startMs)}</span>
                    <span className="min-w-0 flex-1">{c.title}<span className="block text-muted">{c.station.name}{way && `, ${khz(way.hz)}${here ? `, ${CHANCE[way.chance]}` : ""}`}</span></span>
                  </label>
                </li>
              )
            })}
            {!rows.length && <li className="p-2 text-muted">No chart is chosen.</li>}
          </ul>
          {last && last.log.length > 0 && (
            <ul aria-label="What came of the plan" className="max-h-24 shrink-0 overflow-y-auto">
              {last.log.map((l) => <li key={`${l.atMs} ${l.text}`}><span className="font-mono">{clock(l.atMs)}</span> {l.text}</li>)}
            </ul>
          )}
          <p className="text-muted">Times are UTC, from the United States National Weather Service’s list of {LIST_DATE}, and may have changed. Frequencies are the published ones; the dial is set {BELOW_HZ / 1000} kHz lower in upper sideband. {here ? "The chance is a rule of thumb from the distance and the sun, not a forecast." : "Enter your grid under Messages to see which frequency has the best chance."}</p>
        </div>
      )}
    </>
  )
}
