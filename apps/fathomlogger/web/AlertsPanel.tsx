import type { Backend } from "./api.ts"
import { Phones } from "./Phones.tsx"
import { Button } from "@fathom/ui"
import { useEffect, useState } from "react"

import {
  ALERT_KINDS, ALERT_WHERE, alertText, canSpeak, EACH_TIME, firedList, keepSound, MODE_GROUPS, ownSound, playAlert, playLogged, profileName, readSound, speakAlert,
  spokenText, WORDS, type Alert,
  type AlertChoice, type AlertKind, type AlertProfile, type AlertSettings, type AlertWhere, type Fired, type Notice,
} from "./alerts.ts"
import { PITCHES, RATES, SPELLINGS, voiceNames, type Speech } from "./speech.ts"
import { HEIGHTS, HOW_MANY, keysOf, soundName, TUNES, VOICES, type Sound } from "./sounds.ts"
import { BANDS } from "./bandmap.ts"
import { utcClock } from "./entry.ts"
import { ALERT_FEEDS, type ScriptView } from "./roster.ts"
import { FEEDS, type Feed } from "./rules.ts"

/** Made up, to show what the operator's words come out as. */
const EXAMPLE: Alert = {
  kind: "watched", call: "N0CALL", band: "20M", mode: "CW", mhz: "14.025", why: "watched: Friend",
  entity: "United States", reference: "US-9999", comment: "CQ POTA", sources: ["cluster"],
}

const MUTED = "Every sound is muted"

const toggled = (kinds: AlertKind[], kind: AlertKind, on: boolean) =>
  ALERT_KINDS.map(([k]) => k).filter((k) => (k === kind ? on : kinds.includes(k)))

/** The button goes away with its row. The dialog keeps the keyboard, so Escape still closes it. */
const keepKeyboard = (button: HTMLElement) => button.closest<HTMLElement>("[role=dialog]")?.focus()

/** When to say that a spot is worth working. Every change applies at once. */
export function AlertsPanel({ backend, settings, last, field, fired, script, onScript, onChange }: {
  backend: Backend
  script: ScriptView
  onScript: (what: "choose" | "forget" | "test" | Omit<ScriptView, "path" | "runs">) => void
  settings: AlertSettings
  last: Notice | null
  /** The input style the rest of the window uses. */
  field: string
  onChange: (next: AlertSettings) => void
  /** Stations that have alerted. Taking one out lets it alert again. */
  fired: Fired
}) {
  const [said, setSaid] = useState("")
  const [voice, setVoice] = useState(canSpeak)
  const [voices, setVoices] = useState(ownVoices)
  const [sounds, setSounds] = useState(() => Object.fromEntries(ALERT_KINDS.map(([kind]) => [kind, ownSound(localStorage, kind)?.name ?? ""])))
  const [choosing, setChoosing] = useState<AlertKind | null>(null)
  const [outputs, setOutputs] = useState<string[]>([])
  const [radio, setRadio] = useState("")
  const look = () => {
    backend.voiceDevices().then((all) => setOutputs(all.outputs), (e) => setSaid(String(e)))
    backend.voiceView().then((view) => setRadio(view.radio), () => {})
  }
  useEffect(look, [backend])
  const hear = (play: () => Promise<boolean>) => {
    if (settings.mute) return setSaid(MUTED)
    play().then((played) => setSaid(played ? "" : "The system did not play the sound"), (e) => setSaid(String(e)))
  }
  const [stations, setStations] = useState(() => firedList(fired))
  useEffect(() => {
    if (typeof speechSynthesis === "undefined") return
    // Some systems list their voices only after a moment.
    const look = () => { setVoice(canSpeak()); setVoices(ownVoices()) }
    speechSynthesis.addEventListener?.("voiceschanged", look)
    return () => speechSynthesis.removeEventListener?.("voiceschanged", look)
  }, [])

  return (
    <div className="flex max-h-[70vh] flex-col gap-4 overflow-auto text-sm">
      <label className="flex items-center gap-2 font-medium">
        <input type="checkbox" checked={settings.on} onChange={(e) => onChange({ ...settings, on: e.target.checked })} />
        Alert on spots
      </label>
      <div className="flex flex-wrap items-center gap-4">
        <label className="flex items-center gap-2">
          <input type="checkbox" checked={settings.mute} onChange={(e) => onChange({ ...settings, mute: e.target.checked })} />
          Mute every sound (Alt+N)
        </label>
        <label className="flex items-center gap-2">
          <input type="checkbox" checked={settings.logged} onChange={(e) => onChange({ ...settings, logged: e.target.checked })} />
          Sound when a contact is logged
        </label>
        <Button size="sm" variant="ghost" aria-label="Play the sound for a logged contact" onClick={() => hear(() => playLogged(settings.volume))}>Play</Button>
      </div>
      <section aria-label="Alert for">
        <h3 className="mb-1 font-medium">Alert for</h3>
        {ALERT_KINDS.map(([kind, label]) => (
          <div key={kind} className="flex items-center justify-between">
            <label className="flex items-center gap-2">
              <input type="checkbox" checked={settings.kinds.includes(kind)} onChange={(e) => onChange({ ...settings, kinds: toggled(settings.kinds, kind, e.target.checked) })} />
              {label}
            </label>
            <span className="flex items-center gap-3">
            <label className="flex items-center gap-2 text-muted">
              <input type="checkbox" aria-label={`Highlight ${label.toLowerCase()} in the lists`} checked={settings.marks.includes(kind)} onChange={(e) => onChange({ ...settings, marks: toggled(settings.marks, kind, e.target.checked) })} />
              Highlight
            </label>
            <Button size="sm" variant="ghost" aria-label={`Play the sound for ${label}`} onClick={() => hear(() => playAlert(kind, settings.volume, settings.tones[kind]))}>Play</Button>
            {!sounds[kind] && <Button size="sm" variant="ghost" aria-expanded={choosing === kind} aria-label={`Choose a sound for ${label} from the library`} onClick={() => setChoosing(choosing === kind ? null : kind)}>
              {settings.tones[kind] ? "Chosen sound…" : "Library…"}
            </Button>}
            {sounds[kind] ? (
              <Button size="sm" variant="ghost" title={sounds[kind]} aria-label={`Use the usual sound for ${label} instead of ${sounds[kind]}`} onClick={() => {
                keepSound(localStorage, kind, null)
                setSounds((now) => ({ ...now, [kind]: "" }))
                setSaid("The usual sound is back")
              }}>Usual sound</Button>
            ) : (
              <label className="cursor-pointer whitespace-nowrap rounded px-3 py-1 focus-within:outline">
                Own sound…
                <input type="file" accept="audio/*" className="sr-only" aria-label={`Own sound for ${label}`} onChange={async (e) => {
                  const file = e.target.files?.[0]
                  e.target.value = ""
                  if (!file) return
                  try {
                    const sound = await readSound(file)
                    keepSound(localStorage, kind, sound)
                    setSounds((now) => ({ ...now, [kind]: sound.name }))
                    setSaid(`${sound.name} is the sound for ${label.toLowerCase()}`)
                  } catch (problem) {
                    setSaid(problem instanceof DOMException ? "There is no room left to keep that sound" : (problem as Error).message)
                  }
                }} />
              </label>
            )}
            </span>
          </div>
        ))}
        {choosing && !sounds[choosing] && (
          <Library kind={choosing} chosen={settings.tones[choosing]} volume={settings.volume} field={field} onSaid={setSaid} onChange={(tone) => {
            const tones = { ...settings.tones }
            if (tone) tones[choosing] = tone
            else delete tones[choosing]
            onChange({ ...settings, tones })
          }} />
        )}
      </section>
      <Profiles settings={settings} voice={voice} field={field} onChange={onChange} />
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
            if (e.target.checked) speakAlert("Alerts will be spoken", settings.speech)
            onChange({ ...settings, speak: e.target.checked })
          }} />
          Speech
        </label>
        <label className="flex items-center gap-2">
          Volume of sounds
          <input type="range" min={0} max={100} value={Math.round(settings.volume * 100)} onChange={(e) => onChange({ ...settings, volume: Number(e.target.value) / 100 })} />
        </label>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <label>
          Play sounds on{" "}
          <select className={field} value={settings.output} onChange={(e) => onChange({ ...settings, output: e.target.value })}>
            <option value="">this computer's usual output</option>
            {[...new Set([...outputs, settings.output])].filter((n) => n && (n !== radio || n === settings.output)).map((n) => <option key={n} value={n}>{outputs.includes(n) ? n : `${n} (not found)`}</option>)}
          </select>
        </label>
        <Button size="sm" variant="ghost" onClick={look}>Refresh audio devices</Button>
        <p className="w-full text-xs text-muted">Speech always uses the usual output. The radio's sound card, as chosen for recordings, is not offered.</p>
      </div>
      {voice && <SpeechChoice speech={settings.speech} voices={voices} field={field} onChange={(speech) => onChange({ ...settings, speech })} />}
      <label className="flex items-center gap-2">
        <input type="checkbox" checked={settings.center} onChange={(e) => onChange({ ...settings, center: e.target.checked })} />
        Center the open map on the station
      </label>
      <section aria-label="Your own words" className="flex flex-col gap-1">
        <label className="flex items-center gap-2">
          Say
          <input className={`${field} flex-1`} maxLength={200} placeholder="{call} on {band}, {why}" value={settings.words} onChange={(e) => onChange({ ...settings, words: e.target.value })} />
          <Button size="sm" variant="ghost" disabled={!voice} onClick={() => speakAlert(spokenText([EXAMPLE], settings.words, settings.speech.spelling), settings.speech)}>Speak</Button>
        </label>
        <p className="text-xs text-muted">For one station. Leave it empty for the usual words. It can take in {WORDS.map((w) => `{${w}}`).join(" ")}.</p>
        <p className="text-xs">Example: <output aria-label="Example alert">{alertText([EXAMPLE], settings.words)}</output></p>
      </section>
      {!voice && <p className="text-xs text-muted">This computer has no voice of its own for speech.</p>}
      <div className="flex flex-wrap items-center gap-3">
        <label>
          Each station alerts{" "}
          <select className={field} value={settings.again} onChange={(e) => onChange({ ...settings, again: Number(e.target.value) })}>
            {[...new Set([0, EACH_TIME, 10, 30, 60, settings.again])].sort((a, b) => a - b).map((m) => (
              <option key={m} value={m}>{m === EACH_TIME ? "each time it is heard" : m ? `again after ${m} minutes` : "once"}</option>
            ))}
          </select>
        </label>
        <Button size="sm" variant="outline" onClick={() => {
          fired.clear()
          setStations([])
          setSaid("Every station can alert again")
        }}>Reset all</Button>
      </div>
      {stations.length > 0 && (
        <section aria-label="Stations that have alerted">
          <h3 className="mb-1 font-medium">Have alerted</h3>
          <ul className="max-h-40 overflow-auto">
            {stations.map(({ key, at }) => (
              <li key={key} className="flex items-center gap-2">
                <span className="font-mono text-xs text-muted">{utcClock(new Date(at))}</span>
                <span className="min-w-0 flex-1 font-mono">{key}</span>
                <Button size="sm" variant="ghost" aria-label={`Let ${key} alert again`} onClick={(e) => {
                  keepKeyboard(e.currentTarget)
                  fired.delete(key)
                  setStations(firedList(fired))
                  setSaid(`${key} can alert again`)
                }}>Rearm</Button>
              </li>
            ))}
          </ul>
        </section>
      )}
      <Phones backend={backend} field={field} />
      <section aria-label="Script" className="flex flex-col gap-1">
        <h3 className="font-medium">Script</h3>
        {script.path ? (
          <>
            <p className="break-all font-mono text-xs">{script.path}</p>
            <div className="flex flex-wrap items-center gap-3">
              <label className="flex items-center gap-2"><input type="checkbox" checked={script.on} onChange={(e) => onScript({ ...script, on: e.target.checked })} />Start it for alerts</label>
              {ALERT_FEEDS.map(([feed, label]) => <label key={feed} className="flex items-center gap-2"><input type="checkbox" checked={script[feed]} onChange={(e) => onScript({ ...script, [feed]: e.target.checked })} />{label}</label>)}
              <Button size="sm" variant="ghost" onClick={() => onScript("test")}>Test</Button>
              <Button size="sm" variant="ghost" onClick={(e) => {
                keepKeyboard(e.currentTarget)
                onScript("forget")
              }}>Remove script</Button>
            </div>
            {script.runs.length > 0 && (
              <ul aria-label="Script runs" className="max-h-24 overflow-auto text-xs">
                {script.runs.map((r, i) => <li key={`${r.atMs} ${i}`}><span className="font-mono text-muted">{utcClock(new Date(r.atMs))}</span> {r.problem ? `Failed: ${r.problem}` : "Went well"}</li>)}
              </ul>
            )}
          </>
        ) : (
          <Button size="sm" variant="outline" className="self-start" onClick={() => onScript("choose")}>Choose a script…</Button>
        )}
        <p className="text-xs text-muted">A program on this computer that you trust. It gets the spot list as JSON when a spot alerts. Alt+S switches it off and on.</p>
      </section>
      <p role="status" className="min-h-4 text-xs text-muted">{said}</p>
      {last && <p>Last alert <span className="font-mono">{last.at}</span> UTC: {last.text}</p>}
      <p className="text-xs text-muted">A highlighted spot has a bar beside it in the list and band map, also while alerts are off. Alerts do not depend on what the spot list shows. With no radio reading, every band counts. Ignored stations, stations already worked and your own call never alert. A station counts apart on each band and mode.</p>
    </div>
  )
}

const ownVoices = () => (typeof speechSynthesis === "undefined" ? [] : voiceNames(speechSynthesis.getVoices()))

/** How alerts are read aloud. */
function SpeechChoice({ speech, voices, field, onChange }: { speech: Speech; voices: string[]; field: string; onChange: (next: Speech) => void }) {
  const slider = (label: string, key: "rate" | "pitch" | "volume", [low, high]: readonly [number, number]) => (
    <label className="flex items-center gap-2">
      {label}
      <input type="range" min={low * 100} max={high * 100} step={5} value={Math.round(speech[key] * 100)} aria-valuetext={`${Math.round(speech[key] * 100)} percent`} onChange={(e) => onChange({ ...speech, [key]: Number(e.target.value) / 100 })} />
      <span className="w-10 text-right font-mono text-xs">{Math.round(speech[key] * 100)}%</span>
    </label>
  )
  return (
    <fieldset className="rounded border border-line px-2 py-1">
      <legend className="text-xs">Speech</legend>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <label className="flex min-w-0 items-center gap-2">Voice
          <select className={`${field} min-w-0 max-w-56`} value={voices.includes(speech.voice) ? speech.voice : ""} onChange={(e) => onChange({ ...speech, voice: e.target.value })}>
            <option value="">The computer's usual one</option>
            {voices.map((name) => <option key={name}>{name}</option>)}
          </select>
        </label>
        <label className="flex items-center gap-2">Calls and grids
          <select className={field} value={speech.spelling} onChange={(e) => onChange({ ...speech, spelling: e.target.value as Speech["spelling"] })}>
            {SPELLINGS.map(([id, label]) => <option key={id} value={id}>{label}</option>)}
          </select>
        </label>
        {slider("Speed", "rate", RATES)}
        {slider("Pitch", "pitch", PITCHES)}
        {slider("Volume of speech", "volume", [0, 1])}
      </div>
    </fieldset>
  )
}

/** The sounds this app makes itself. Each change is played. */
function Library({ kind, chosen, volume, field, onSaid, onChange }: {
  kind: AlertKind; chosen: Sound | undefined; volume: number; field: string; onSaid: (said: string) => void; onChange: (tone: Sound | null) => void
}) {
  const now = chosen ?? { tune: "rise", voice: "plain", height: "middle" } as const
  const choose = (change: Partial<Sound>) => {
    const tone = { ...now, ...change }
    onChange(tone)
    void playAlert(kind, volume, tone).then((played) => onSaid(played ? soundName(tone) : "The system did not play the sound"), (e) => onSaid(String(e)))
  }
  const names = <T extends Record<string, readonly [string, unknown]>>(from: T) =>
    keysOf(from).map((key) => <option key={String(key)} value={String(key)}>{from[key][0]}</option>)
  const label = ALERT_KINDS.find(([k]) => k === kind)![1]
  return (
    <fieldset className="mt-1 rounded border border-line px-2 py-1">
      <legend className="text-xs">Sound for {label.toLowerCase()}, {HOW_MANY} to choose from</legend>
      <div className="flex flex-wrap items-center gap-2">
        <select aria-label="Tune" className={field} value={now.tune} onChange={(e) => choose({ tune: e.target.value as Sound["tune"] })}>{names(TUNES)}</select>
        <select aria-label="Voice" className={field} value={now.voice} onChange={(e) => choose({ voice: e.target.value as Sound["voice"] })}>{names(VOICES)}</select>
        <select aria-label="Height" className={field} value={now.height} onChange={(e) => choose({ height: e.target.value as Sound["height"] })}>{names(HEIGHTS)}</select>
        <Button size="sm" variant="outline" onClick={() => choose({})}>{chosen ? "Play" : "Use this"}</Button>
        {chosen && <Button size="sm" variant="ghost" onClick={() => {
          onChange(null)
          onSaid("The usual sound is back")
        }}>Usual sound</Button>}
      </div>
    </fieldset>
  )
}

/** Other choices for a band or a kind of mode. */
function Profiles({ settings, voice, field, onChange }: { settings: AlertSettings; voice: boolean; field: string; onChange: (next: AlertSettings) => void }) {
  const [band, setBand] = useState("")
  const [group, setGroup] = useState<AlertProfile["group"]>("")
  const [feed, setFeed] = useState<Feed>("")
  const { profiles } = settings
  const next = { band, group, ...(feed && { feed }) }
  const taken = profiles.some((p) => profileName(p) === profileName(next))
  const set = (at: number, change: Partial<AlertChoice>) => onChange({ ...settings, profiles: profiles.map((p, n) => (n === at ? { ...p, ...change } : p)) })
  return (
    <section aria-label="Bands and modes with their own alerts">
      <h3 className="mb-1 font-medium">Different on some bands, modes and feeds</h3>
      {profiles.map((p, at) => (
        <fieldset key={profileName(p)} className="mb-2 rounded border border-line px-2 py-1">
          <legend className="font-mono text-xs">{profileName(p)}</legend>
          <div className="flex flex-wrap items-center gap-x-4">
            {ALERT_KINDS.map(([kind, label]) => (
              <label key={kind} className="flex items-center gap-2">
                <input type="checkbox" checked={p.kinds.includes(kind)} onChange={(e) => set(at, { kinds: toggled(p.kinds, kind, e.target.checked) })} />
                {label}
              </label>
            ))}
            <label className="flex items-center gap-2"><input type="checkbox" checked={p.sound} onChange={(e) => set(at, { sound: e.target.checked })} />Sound</label>
            <label className="flex items-center gap-2"><input type="checkbox" checked={p.speak} disabled={!voice && !p.speak} onChange={(e) => set(at, { speak: e.target.checked })} />Speech</label>
            <Button size="sm" variant="ghost" className="ml-auto" aria-label={`Remove the alerts for ${profileName(p)}`} onClick={(e) => {
              keepKeyboard(e.currentTarget)
              onChange({ ...settings, profiles: profiles.filter((_, n) => n !== at) })
            }}>Remove</Button>
          </div>
          <div className="flex flex-wrap items-center gap-x-4 text-muted">
            <span>Highlight:</span>
            {ALERT_KINDS.map(([kind, label]) => (
              <label key={kind} className="flex items-center gap-2">
                <input type="checkbox" aria-label={`Highlight ${label.toLowerCase()} on ${profileName(p)}`} checked={p.marks.includes(kind)} onChange={(e) => set(at, { marks: toggled(p.marks, kind, e.target.checked) })} />
                {label}
              </label>
            ))}
          </div>
          {!p.kinds.length && <p className="text-xs text-muted">Quiet: nothing alerts here.</p>}
        </fieldset>
      ))}
      <div className="flex items-center gap-2">
        <select aria-label="Band with its own alerts" className={field} value={band} onChange={(e) => setBand(e.target.value)}>
          <option value="">Any band</option>
          {Object.keys(BANDS).map((b) => <option key={b}>{b}</option>)}
        </select>
        <select aria-label="Mode with its own alerts" className={field} value={group} onChange={(e) => setGroup(e.target.value as AlertProfile["group"])}>
          <option value="">Any mode</option>
          {MODE_GROUPS.map((g) => <option key={g}>{g}</option>)}
        </select>
        <select aria-label="Feed with its own alerts" className={field} value={feed} onChange={(e) => setFeed(e.target.value as Feed)}>
          {FEEDS.map(([f, label]) => <option key={f} value={f}>{label}</option>)}
        </select>
        <Button size="sm" variant="outline" disabled={taken || !(band || group || feed)} onClick={() => {
          onChange({ ...settings, profiles: [...profiles, { ...next, kinds: settings.kinds, marks: settings.marks, sound: settings.sound, speak: settings.speak }] })
        }}>Add</Button>
      </div>
    </section>
  )
}
