import { useEffect, useState } from "react"
import { cn } from "@fathom/ui"

import type { Backend, Device } from "./api.ts"
import { utcTime } from "./decodes.ts"
import { clockText, type Settings } from "./settings.ts"
import { decibels, voiceText, type Voice } from "./voice.ts"

/** What is received of digital voice, and where its speech is played. */
export function VoicePanel({ voice, settings, onSettings, running, backend }: {
  voice: Voice
  settings: Settings
  onSettings: (change: Partial<Settings>) => void
  running: boolean
  backend: Pick<Backend, "soundDevices">
}) {
  const [outputs, setOutputs] = useState<Device[]>([])
  const [problem, setProblem] = useState("")
  useEffect(() => {
    backend.soundDevices().then((all) => setOutputs(all.outputs), (e) => setProblem(String(e)))
  }, [backend])
  const feedsRadio = (o: Device) => (settings.output?.kind === "default" ? o.default : settings.output?.name === o.label)
  const { speaker } = settings
  const { now } = voice
  const fact = (name: string, value: string) => (
    <div className="flex justify-between gap-2"><dt className="text-muted">{name}</dt><dd className="font-mono">{value}</dd></div>
  )
  return (
    <section aria-label="Digital voice" className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto border-line p-4 text-sm max-[959px]:border-t min-[960px]:w-[360px] min-[960px]:flex-none min-[960px]:border-l">
      <p role="status" className="text-base">{voiceText(voice, running)}</p>
      <dl className="flex flex-col gap-1">
        {fact("Time", now ? clockText(now.seconds) : "–")}
        {fact("Signal over noise", now ? decibels(now.snr_db) : "–")}
        {fact("Off the right frequency", now ? `${now.off_hz < 0 ? "−" : ""}${Math.abs(Math.round(now.off_hz))} Hz` : "–")}
      </dl>
      <div className="flex flex-col gap-1 border-t border-line pt-3">
        <label className="flex items-center justify-between gap-2">Play speech on
          <select className="w-48 min-w-0 rounded border border-line bg-panel px-2 py-1" value={speaker ?? ""} onChange={(e) => onSettings({ speaker: e.target.value || null })}>
            <option value="">Not chosen, silent</option>
            {speaker !== null && !outputs.some((o) => o.label === speaker) && <option value={speaker}>{speaker} (not found)</option>}
            {outputs.map((o) => <option key={o.label} value={o.label} disabled={feedsRadio(o)}>{o.label}{feedsRadio(o) ? " (feeds the radio)" : ""}</option>)}
          </select>
        </label>
        {(voice.speaker?.why || problem) && <p role="alert" className="text-xs text-amber">{voice.speaker?.why ? `No speech is played: ${voice.speaker.why}` : problem}</p>}
      </div>
      <div className="flex shrink-0 flex-col gap-2 border-t border-line pt-3">
        <h2 className="font-medium">Received</h2>
        {voice.overs.length === 0 && <p className="text-muted">Nothing yet</p>}
        <ol className="flex flex-col gap-1">
          {voice.overs.map((o, n) => (
            <li key={voice.overs.length - n} className="flex justify-between gap-2">
              <span className="font-mono">{o.own ? "Not live" : utcTime(o.startedMs)}</span>
              <span className={cn(!o.finished && "text-muted")}>{o.finished ? "" : "signal lost, "}{clockText(o.seconds)}, {decibels(o.snrDb)}</span>
            </li>
          ))}
        </ol>
      </div>
      <p className="text-xs text-muted">Receives the second version of FreeDV’s RADE signal. Use the sideband that is usual on the band, and a filter that lets 1000 to 1950 Hz through.</p>
    </section>
  )
}
