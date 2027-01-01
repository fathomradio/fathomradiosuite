import { Button } from "@fathom/ui"

import { DWELLS, HOLDS, scanText, type Scan, type ScanSettings } from "./scan.ts"

/** Starts and shows the rounds through the ranked stations, one for each radio. */
export function ScanBar({ scans, radios, count, ears, settings, field, onSettings, onStart, onGoOn, onStop }: {
  scans: Readonly<Record<string, Scan>>
  /** The logger's own radio is "". `stop` says why it cannot scan, or is empty. */
  radios: { name: string; stop: string }[]
  /** Stations to go to. */
  count: number
  /** What other receivers hear, or empty without one. */
  ears: string
  settings: ScanSettings
  field: string
  onSettings: (change: Partial<ScanSettings>) => void
  onStart: (radio: string) => void
  onGoOn: (radio: string) => void
  onStop: (radio: string) => void
}) {
  const several = radios.length > 1
  const free = radios.filter((r) => !scans[r.name])
  return (
    <>
      {Object.entries(scans).map(([radio, scan]) => (
        <div key={radio} role="group" aria-label={radio ? `Scan on ${radio}` : "Scan"} className="flex flex-wrap items-center gap-1 border-b border-line px-2 py-1 text-xs">
          <span role="status" className="mr-auto">{radio && `${radio}: `}{scanText(scan)}. {count} in the round.</span>
          <Button size="sm" variant="outline" onClick={() => onGoOn(radio)}>Continue scan</Button>
          <Button size="sm" variant="outline" onClick={() => onStop(radio)}>Stop</Button>
        </div>
      ))}
      {free.length > 0 && (
        <details className="border-b border-line px-2 py-1 text-xs">
          <summary className="cursor-pointer text-muted">Scan these stations: {count}</summary>
          <div role="group" aria-label="Start a scan" className="my-1 flex flex-wrap items-center gap-x-3 gap-y-1">
            {free.map(({ name, stop }) => (
              <span key={name} className="flex items-center gap-1">
                <Button size="sm" disabled={!!stop || count === 0} onClick={() => onStart(name)}>{name ? `Start on ${name}` : several ? "Start on this radio" : "Start"}</Button>
                {stop && <span className="text-muted">{stop[0].toUpperCase() + stop.slice(1)}</span>}
              </span>
            ))}
            <label>Listen <select className={field} value={settings.dwellS} onChange={(e) => onSettings({ dwellS: Number(e.target.value) })}>
              {DWELLS.map((s) => <option key={s} value={s}>{s} s</option>)}
            </select></label>
            <label>Wait at a decoded one <select className={field} value={settings.holdS} onChange={(e) => onSettings({ holdS: Number(e.target.value) })}>
              {HOLDS.map((s) => <option key={s} value={s}>{s ? `${s} s` : "until I continue"}</option>)}
            </select></label>
            <label className="flex items-center gap-1"><input type="checkbox" checked={settings.needed} onChange={(e) => onSettings({ needed: e.target.checked })} />Only needed and watched</label>
            <label className="flex items-center gap-1"><input type="checkbox" checked={settings.heard} onChange={(e) => onSettings({ heard: e.target.checked })} />Only heard here</label>
            {ears && <label className="flex items-center gap-1"><input type="checkbox" checked={settings.silent} onChange={(e) => onSettings({ silent: e.target.checked })} />Leave out where the other receiver hears nothing</label>}
          </div>
          {ears && <p role="status">{ears}.</p>}
          <p className="text-muted">It tunes your radio from station to station and only receives. It ends when someone tunes the radio or something transmits.</p>
        </details>
      )}
    </>
  )
}
