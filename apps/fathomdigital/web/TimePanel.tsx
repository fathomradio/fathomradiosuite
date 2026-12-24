import { useEffect, useRef, useState } from "react"
import { Button, cn } from "@fathom/ui"

import type { Backend, RadioView } from "./api.ts"
import { MAX_CLOCK_MS } from "./settings.ts"
import { aheadText, lately, lockText, mhz, search, steadyText, type Found, type TimeSecond } from "./timesignal.ts"
import { utcMinute } from "./shots.ts"

/** What the time signals say, and the search for the best of their frequencies. */
export function TimePanel({ second, live, clockMs, onClock, radio, running, backend, onForget }: {
  second: TimeSecond | null
  /** Not a recording and not a test, so it says something about this computer's clock. */
  live: boolean
  clockMs: number
  onClock: (ms: number) => void
  /** The station's radio, when it is followed and answers. */
  radio: RadioView | null
  running: boolean
  backend: Pick<Backend, "tune">
  onForget: () => void
}) {
  const now = useRef({ second, radio })
  now.current = { second, radio }
  const stop = useRef(false)
  const [at, setAt] = useState<number | null>(null)
  const [found, setFound] = useState<Found[]>([])
  const [said, setSaid] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const gone = useRef(false)
  useEffect(() => {
    gone.current = false
    return () => {
      gone.current = true
    }
  }, [])
  // Another mode ends it too, and the dial goes back.
  const go = async () => {
    stop.current = false
    setBusy(true)
    setSaid(null)
    const end = await search({
      dial: () => (now.current.radio ? { hz: now.current.radio.hz, mode: now.current.radio.mode } : null),
      tune: backend.tune,
      heard: () => now.current.second,
      forget: onForget,
      wait: (ms) => new Promise((done) => setTimeout(done, ms)),
      stopped: () => stop.current || gone.current,
      report: (list, hz) => {
        setFound(list)
        setAt(hz)
      },
    })
    setSaid(end ?? "Stopped. The radio is back where it was.")
    setBusy(false)
  }
  const utc = second?.utc_ms ?? null
  const ahead = live ? second?.ahead_ms ?? null : null
  const [readings, setReadings] = useState<number[]>([])
  useEffect(() => setReadings((old) => lately(old, ahead)), [second, ahead])
  const steady = steadyText(readings)
  const fact = (name: string, value: string) => (
    <div className="flex justify-between gap-2"><dt className="text-muted">{name}</dt><dd>{value}</dd></div>
  )
  return (
    <section aria-label="Time signal" className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto border-line p-4 text-sm max-[959px]:border-t min-[960px]:w-[360px] min-[960px]:flex-none min-[960px]:border-l">
      <div>
        <p className="font-mono text-3xl">{utc === null ? "--:--:--" : new Date(utc).toISOString().slice(11, 19)} <span className="text-base text-muted">UTC</span></p>
        <p className="text-muted">{utc === null ? " " : `${utcMinute(utc).slice(0, 10)}, day ${Math.floor((utc - Date.UTC(new Date(utc).getUTCFullYear(), 0, 1)) / 86_400_000) + 1}`}</p>
      </div>
      <p role="status">{running ? lockText(second) : "Receive is off"}</p>
      {second && (
        <dl className="flex flex-col gap-1">
          {fact("Station", second.other_db === null ? second.station : "WWV and WWVH, " + second.station + " stronger")}
          {fact("Ticks above the noise", `${Math.round(second.tick_db)} dB${second.other_db === null ? "" : ` and ${Math.round(second.other_db)} dB`}`)}
          {second.second !== null && fact("Second", String(second.second))}
          {ahead !== null && fact("This computer’s clock", aheadText(ahead))}
          {steady && fact("Readings agree within", steady)}
          {second.ut1_tenths !== null && fact("UT1 less UTC", `${second.ut1_tenths < 0 ? "−" : "+"}${Math.abs(second.ut1_tenths) / 10} s`)}
          {second.summer !== null && fact("United States", second.summer ? "daylight saving time" : "standard time")}
          {second.leap && fact("Leap second", "at the end of this month")}
        </dl>
      )}
      {ahead !== null && (
        <div className="flex flex-col gap-1">
          <Button size="sm" variant="outline" disabled={Math.abs(ahead) > MAX_CLOCK_MS || Math.abs(clockMs + ahead) < 20} onClick={() => onClock(-ahead)}>Use this for FT8 and FT4</Button>
          <p className="text-xs text-muted">{Math.abs(clockMs + ahead) < 20 ? "FT8 and FT4 use this now, until the program ends." : "It holds the delay of the signal and of the sound card, which makes the clock look ahead. No reading shows how much that is. The computer’s own clock is not set."}</p>
        </div>
      )}
      <div className="flex flex-col gap-2 border-t border-line pt-3">
        <Button size="sm" variant="outline" disabled={!busy && (!radio || !live || !running)} onClick={() => (busy ? (stop.current = true) : go())}>{busy ? "Stop the search" : "Find the best frequency"}</Button>
        <p role="status" className={cn("text-xs", said ? "" : "text-muted")}>{at !== null ? `Listening on ${mhz(at)}` : said ?? (radio ? "Tunes the radio to six frequencies in AM, for about 80 seconds in all." : "Turn on the radio under Frequency to use it.")}</p>
        {found.length > 0 && (
          <ol className="flex flex-col gap-1">
            {found.map((f) => (
              <li key={f.hz} className="flex justify-between gap-2"><span>{mhz(f.hz)}</span><span className={cn(f.db === null && "text-muted")}>{f.db === null ? f.why : `${f.station}, ${Math.round(f.db)} dB`}</span></li>
            ))}
          </ol>
        )}
      </div>
      <p className="text-xs text-muted">Receive in AM. The time code is a 100 Hz tone, which a filter for speech takes away.</p>
    </section>
  )
}
