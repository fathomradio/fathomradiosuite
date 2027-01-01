import { useEffect, useState } from "react"

import type { PracticeDesk } from "./practice-desk.ts"
import { practiceLine, type PracticeWay } from "./practice.ts"

const FIELD = "h-7 rounded-md border border-line bg-abyss px-1 text-ink"

/** Says that nothing here is real, and how the made-up stations are. */
export function PracticeBar({ practice }: { practice: PracticeDesk }) {
  const [settings, setSettings] = useState(practice.settings)
  const [said, setSaid] = useState(() => practiceLine(practice.marked()))
  useEffect(() => practice.onMarked(() => setSaid(practiceLine(practice.marked()))), [practice])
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
      <label className="flex items-center gap-1">Speed, WPM
        <input className={`${FIELD} w-14`} type="number" min={12} max={45} value={settings.wpm} onChange={(e) => {
          const wpm = Number(e.target.value)
          if (wpm >= 12 && wpm <= 45) change({ wpm })
        }} /> WPM
      </label>
      <label className="flex items-center gap-1">At once
        <select className={FIELD} value={settings.callers} disabled={settings.way === "search"} onChange={(e) => change({ callers: Number(e.target.value) })}>
          {[1, 2, 3, 4, 5].map((n) => <option key={n}>{n}</option>)}
        </select>
      </label>
      <label className="flex items-center gap-1">Noise
        <input type="range" min={0} max={1} step={0.05} value={settings.noise} onChange={(e) => change({ noise: Number(e.target.value) })} />
      </label>
      <span role="status" className="font-mono">{said}</span>
    </section>
  )
}
