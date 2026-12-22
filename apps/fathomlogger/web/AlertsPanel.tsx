import { Button } from "@fathom/ui"
import { useEffect, useState } from "react"

import { ALERT_KINDS, ALERT_WHERE, canSpeak, playAlert, speakAlert, type AlertSettings, type AlertWhere, type Notice } from "./alerts.ts"

/** When to say that a spot is worth working. Every change applies at once. */
export function AlertsPanel({ settings, last, field, onChange, onReset }: {
  settings: AlertSettings
  last: Notice | null
  /** The input style the rest of the window uses. */
  field: string
  onChange: (next: AlertSettings) => void
  /** Let every station alert again. */
  onReset: () => void
}) {
  const [said, setSaid] = useState("")
  const [voice, setVoice] = useState(canSpeak)
  useEffect(() => {
    if (typeof speechSynthesis === "undefined") return
    // Some systems list their voices only after a moment.
    const look = () => setVoice(canSpeak())
    speechSynthesis.addEventListener?.("voiceschanged", look)
    return () => speechSynthesis.removeEventListener?.("voiceschanged", look)
  }, [])

  return (
    <div className="flex max-h-[70vh] flex-col gap-4 overflow-auto text-sm">
      <label className="flex items-center gap-2 font-medium">
        <input type="checkbox" checked={settings.on} onChange={(e) => onChange({ ...settings, on: e.target.checked })} />
        Alert on spots
      </label>
      <section aria-label="Alert for">
        <h3 className="mb-1 font-medium">Alert for</h3>
        {ALERT_KINDS.map(([kind, label]) => (
          <div key={kind} className="flex items-center justify-between">
            <label className="flex items-center gap-2">
              <input type="checkbox" checked={settings.kinds.includes(kind)} onChange={(e) => onChange({
                ...settings, kinds: ALERT_KINDS.map(([k]) => k).filter((k) => (k === kind ? e.target.checked : settings.kinds.includes(k))),
              })} />
              {label}
            </label>
            <Button size="sm" variant="ghost" aria-label={`Play the sound for ${label}`} onClick={async () => {
              setSaid((await playAlert(kind, settings.volume)) ? "" : "The system did not play the sound")
            }}>Play</Button>
          </div>
        ))}
      </section>
      <label>
        On{" "}
        <select className={field} value={settings.where} onChange={(e) => onChange({ ...settings, where: e.target.value as AlertWhere })}>
          {ALERT_WHERE.map(([where, label]) => <option key={where} value={where}>{label}</option>)}
        </select>
      </label>
      <div className="flex flex-wrap items-center gap-4">
        <label className="flex items-center gap-2">
          <input type="checkbox" checked={settings.sound} onChange={(e) => onChange({ ...settings, sound: e.target.checked })} />
          Sound
        </label>
        <label className="flex items-center gap-2">
          <input type="checkbox" checked={settings.speak} disabled={!voice && !settings.speak} onChange={(e) => {
            if (e.target.checked) speakAlert("Alerts will be spoken", settings.volume)
            onChange({ ...settings, speak: e.target.checked })
          }} />
          Speech
        </label>
        <label className="flex items-center gap-2">
          Volume
          <input type="range" min={0} max={100} value={Math.round(settings.volume * 100)} onChange={(e) => onChange({ ...settings, volume: Number(e.target.value) / 100 })} />
        </label>
      </div>
      {!voice && <p className="text-xs text-muted">This computer has no voice of its own for speech.</p>}
      <div className="flex flex-wrap items-center gap-3">
        <label>
          Each station alerts{" "}
          <select className={field} value={settings.again} onChange={(e) => onChange({ ...settings, again: Number(e.target.value) })}>
            {[...new Set([0, 10, 30, 60, settings.again])].sort((a, b) => a - b).map((m) => (
              <option key={m} value={m}>{m ? `again after ${m} minutes` : "once"}</option>
            ))}
          </select>
        </label>
        <Button size="sm" variant="outline" onClick={() => {
          onReset()
          setSaid("Every station can alert again")
        }}>Reset</Button>
      </div>
      <p role="status" className="min-h-4 text-xs text-muted">{said}</p>
      {last && <p>Last alert <span className="font-mono">{last.at}</span> UTC: {last.text}</p>}
      <p className="text-xs text-muted">Alerts do not depend on what the spot list shows. With no radio reading, every band counts. Ignored stations, stations already worked and your own call never alert. A station counts apart on each band and mode.</p>
    </div>
  )
}
