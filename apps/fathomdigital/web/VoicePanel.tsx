import { useEffect, useRef, useState } from "react"
import { Button, cn } from "@fathom/ui"

import type { Backend, Device } from "./api.ts"
import type { Progress } from "./Composer.tsx"
import { utcTime } from "./decodes.ts"
import { clockText, whyNotTalk, type Settings } from "./settings.ts"
import { decibels, voiceText, type Voice } from "./voice.ts"

/** What is received of digital voice, where its speech is played, and the button to talk. */
export function VoicePanel({ voice, settings, onSettings, running, backend, progress, now: clock, recording, onTalk }: {
  voice: Voice
  settings: Settings
  onSettings: (change: Partial<Settings>) => void
  running: boolean
  backend: Pick<Backend, "soundDevices" | "endSpeech" | "stopSending">
  /** Of what is transmitted now. */
  progress: Progress
  now: number
  /** A recording is open instead of live sound. */
  recording: boolean
  onTalk: () => void
}) {
  const [outputs, setOutputs] = useState<Device[]>([])
  const [inputs, setInputs] = useState<Device[]>([])
  const [problem, setProblem] = useState("")
  useEffect(() => {
    backend.soundDevices().then((all) => { setOutputs(all.outputs); setInputs(all.inputs) }, (e) => setProblem(String(e)))
  }, [backend])
  // Nobody is heard in another mode, so the microphone closes with this one.
  const talking = useRef(false)
  talking.current = progress !== null
  useEffect(() => () => { if (talking.current) backend.stopSending().catch(() => {}) }, [backend])
  const hearsRadio = (i: Device) => settings.source === "device" && (settings.device === null ? i.default : settings.device === i.label)
  const { microphone } = settings
  const whyNot = recording ? "A recording is open, so transmitting is off" : inputs.some((i) => i.label === microphone && hearsRadio(i)) ? "This input hears the radio. Choose your microphone" : whyNotTalk(settings)
  const left = progress && progress !== "asking" && "endsAt" in progress ? Math.max(0, Math.ceil((progress.endsAt - clock) / 1000)) : null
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
        {fact("Frequency offset", now ? `${now.off_hz < 0 ? "−" : ""}${Math.abs(Math.round(now.off_hz))} Hz` : "–")}
      </dl>
      <div className="flex flex-col gap-1 border-t border-line pt-3">
        <label className="flex items-center justify-between gap-2">Play speech on
          <select className="w-48 min-w-0 rounded border border-line bg-panel px-2 py-1" value={speaker ?? ""} onChange={(e) => onSettings({ speaker: e.target.value || null })}>
            <option value="">None, silent</option>
            {speaker !== null && !outputs.some((o) => o.label === speaker) && <option value={speaker}>{speaker} (not found)</option>}
            {outputs.map((o) => <option key={o.label} value={o.label} disabled={feedsRadio(o)}>{o.label}{feedsRadio(o) ? " (feeds the radio)" : ""}</option>)}
          </select>
        </label>
        {(voice.speaker?.why || problem) && <p role="alert" className="text-xs text-amber">{voice.speaker?.why ? `No speech is played: ${voice.speaker.why}` : problem}</p>}
      </div>
      <div className="flex flex-col gap-2 border-t border-line pt-3">
        <label className="flex items-center justify-between gap-2">Microphone
          <select className="w-48 min-w-0 rounded border border-line bg-panel px-2 py-1" disabled={progress !== null} value={microphone ?? ""} onChange={(e) => onSettings({ microphone: e.target.value || null })}>
            <option value="">None chosen</option>
            {microphone !== null && !inputs.some((i) => i.label === microphone) && <option value={microphone}>{microphone} (not found)</option>}
            {inputs.map((i) => <option key={i.label} value={i.label} disabled={hearsRadio(i)}>{i.label}{hearsRadio(i) ? " (hears the radio)" : ""}</option>)}
          </select>
        </label>
        {progress
          ? <Button onClick={() => backend.endSpeech().catch((e) => setProblem(String(e)))} disabled={left === null} title="The radio goes back to receive after the end of the over, in less than a second. Esc stops at once.">{left === null ? "Waiting for the transmitter…" : "End over"}</Button>
          : <Button disabled={whyNot !== null} title={whyNot ?? "Transmits what you say until you press End over"} onClick={onTalk}>Talk</Button>}
        <p role="status" className={cn("text-xs", progress ? "text-amber" : "text-muted")}>{left !== null ? `Transmitting, ${left} s left. Esc stops at once.` : progress ? "" : whyNot ?? "Say your callsign as on any voice mode. It is not sent beside the speech."}</p>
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
      <p className="text-xs text-muted">Receives and transmits the second version of FreeDV’s RADE signal. Use LSB below 10 MHz and USB above, and a filter that lets 1000 to 1950 Hz through.</p>
    </section>
  )
}
