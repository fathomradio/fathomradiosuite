import { useEffect, useState } from "react"

import type { PracticeDesk } from "./practice-desk.ts"
import { kindOf } from "./practice-modes.ts"
import { practiceLine, type PracticeWay } from "./practice.ts"

const FIELD = "h-7 rounded-md border border-line bg-abyss px-1 text-ink"

/** Says that nothing here is real, and how the made-up stations are. */
export function PracticeBar({ practice }: { practice: PracticeDesk }) {
  const [settings, setSettings] = useState(practice.settings)
  const [said, setSaid] = useState(() => practiceLine(practice.marked()))
  useEffect(() => practice.onMarked(() => setSaid(practiceLine(practice.marked()))), [practice])
  // The setting of the speed and the print change by themselves too, when the radio is tuned to another mode.
  const [screen, setScreen] = useState(practice.screen)
  const [heard, setHeard] = useState(practice.heard)
  useEffect(() => {
    const every = setInterval(() => {
      setScreen((was) => {
        const next = practice.screen()
        return JSON.stringify(was) === JSON.stringify(next) ? was : next
      })
      setHeard(practice.heard())
      setSettings(practice.settings())
    }, 100)
    return () => clearInterval(every)
  }, [practice])
  const kind = kindOf(settings.mode)
  const modes = practice.modes()
  const change = (next: Partial<typeof settings>) => {
    practice.change(next)
    setSettings(practice.settings())
  }
  return (
    <section aria-label="Practice" className="flex flex-wrap items-center gap-x-4 gap-y-1 border-b border-amber bg-panel px-4 py-1 text-xs">
      <strong className="text-amber">Practice</strong>
      <span className="text-muted">Simulated stations. Nothing is transmitted, and this log is deleted when the window closes.</span>
      <label className="flex items-center gap-1">Stations
        <select className={FIELD} value={settings.way} onChange={(e) => change({ way: e.target.value as PracticeWay })}>
          <option value="run">answer my CQ</option>
          <option value="search">call CQ</option>
        </select>
      </label>
      {modes.length > 1 && (
        <label className="flex items-center gap-1">Mode
          <select className={FIELD} value={settings.mode} onChange={(e) => change({ mode: e.target.value })}>
            {modes.map((mode) => <option key={mode}>{mode}</option>)}
          </select>
        </label>
      )}
      {kind === "phone" && (
        <label className="flex items-center gap-1">Talking
          <select className={FIELD} value={settings.talk} onChange={(e) => change({ talk: Number(e.target.value) })}>
            {[[0.9, "slowly"], [1.2, "as usual"], [1.6, "fast"]].map(([talk, name]) => <option key={talk} value={talk}>{name}</option>)}
          </select>
        </label>
      )}
      {kind === "cw" && <label className="flex items-center gap-1">Speed, WPM
        <input className={`${FIELD} w-14`} type="number" min={12} max={45} value={settings.wpm} onChange={(e) => {
          const wpm = Number(e.target.value)
          if (wpm >= 12 && wpm <= 45) change({ wpm })
        }} /> WPM
      </label>}
      <label className="flex items-center gap-1">At once
        <select className={FIELD} value={settings.callers} disabled={settings.way === "search"} onChange={(e) => change({ callers: Number(e.target.value) })}>
          {[1, 2, 3, 4, 5].map((n) => <option key={n}>{n}</option>)}
        </select>
      </label>
      <label className="flex items-center gap-1">Noise
        <input type="range" min={0} max={1} step={0.05} value={settings.noise} onChange={(e) => change({ noise: Number(e.target.value) })} />
      </label>
      <span role="status" className="font-mono">{said}</span>
      {kind === "phone" && !heard && <span className="text-amber">This computer has no voice of its own, so what the stations say is written here.</span>}
      {(kind === "text" || !heard) && (
        <ol aria-label="Received" className="h-32 w-full overflow-hidden font-mono text-sm">
          {screen.map((line, n) => <li key={n} className={line.mine ? "text-muted" : "text-ink"}>{line.mine ? "> " : ""}{line.text}</li>)}
        </ol>
      )}
    </section>
  )
}
