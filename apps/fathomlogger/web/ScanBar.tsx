import { Button } from "@fathom/ui"

import { DWELLS, HOLDS, scanText, type Scan, type ScanSettings } from "./scan.ts"

/** Starts and shows the round through the ranked stations. */
export function ScanBar({ scan, count, settings, ready, field, onSettings, onStart, onGoOn, onStop }: {
  scan: Scan | null
  /** Stations it would go to. */
  count: number
  settings: ScanSettings
  /** Why it cannot start, or empty. */
  ready: string
  field: string
  onSettings: (change: Partial<ScanSettings>) => void
  onStart: () => void
  onGoOn: () => void
  onStop: () => void
}) {
  if (scan) return (
    <div role="group" aria-label="Scan" className="flex flex-wrap items-center gap-1 border-b border-line px-2 py-1 text-xs">
      <span role="status" className="mr-auto">{scanText(scan)}. {count} in the round.</span>
      <Button size="sm" variant="outline" onClick={onGoOn}>Go on</Button>
      <Button size="sm" variant="outline" onClick={onStop}>Stop</Button>
    </div>
  )
  return (
    <details className="border-b border-line px-2 py-1 text-xs">
      <summary className="cursor-pointer text-muted">Scan these stations: {count}</summary>
      <div role="group" aria-label="Scan" className="my-1 flex flex-wrap items-center gap-x-3 gap-y-1">
        <Button size="sm" disabled={!!ready || count === 0} title={ready || undefined} onClick={onStart}>Start</Button>
        <label>Listen <select className={field} value={settings.dwellS} onChange={(e) => onSettings({ dwellS: Number(e.target.value) })}>
          {DWELLS.map((s) => <option key={s} value={s}>{s} s</option>)}
        </select></label>
        <label>Wait at a decoded one <select className={field} value={settings.holdS} onChange={(e) => onSettings({ holdS: Number(e.target.value) })}>
          {HOLDS.map((s) => <option key={s} value={s}>{s ? `${s} s` : "until I go on"}</option>)}
        </select></label>
        <label className="flex items-center gap-1"><input type="checkbox" checked={settings.needed} onChange={(e) => onSettings({ needed: e.target.checked })} />Only needed and watched</label>
        <label className="flex items-center gap-1"><input type="checkbox" checked={settings.heard} onChange={(e) => onSettings({ heard: e.target.checked })} />Only heard here</label>
        {ready && <span className="text-muted">{ready}</span>}
      </div>
      <p className="text-muted">It turns the dial of the radio and only receives. It ends when anyone turns the dial or anything transmits.</p>
    </details>
  )
}
