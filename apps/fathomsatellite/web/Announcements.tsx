import { Button } from "@fathom/ui"
import { useEffect, useState, type ReactNode } from "react"
import { DEFAULT_ANNOUNCE, KINDS, ownVoices, PLACEHOLDERS, RANGES, SPELLINGS, unknownWords, type Announce, type How, type Speech } from "./announce.ts"

/** How the page announces passes, and what it has said since it was opened. */
export function Announcements({ value, field, log, push, onChange, onTest }: {
  value: Announce
  field: string
  /** Newest first. */
  log: readonly string[]
  /** The setup for sending them to a phone, when the local app can. */
  push: ReactNode
  onChange: (next: Announce) => void
  /** Announces the selected pass and returns what was said. */
  onTest: () => string
}) {
  const [tested, setTested] = useState("")
  const [voices, setVoices] = useState(ownVoices)
  useEffect(() => {
    if (typeof speechSynthesis === "undefined") return
    // Some systems list their voices only after a moment.
    const look = () => setVoices(ownVoices())
    speechSynthesis.addEventListener?.("voiceschanged", look)
    return () => speechSynthesis.removeEventListener?.("voiceschanged", look)
  }, [])
  const { speech } = value
  const say = (next: Partial<Speech>) => onChange({ ...value, speech: { ...speech, ...next } })
  const slider = (label: string, key: keyof typeof RANGES) => (
    <label className="flex flex-col gap-1 text-xs text-muted">{label}
      <input type="range" min={RANGES[key][0]} max={RANGES[key][1]} step={0.05} value={speech[key]} onChange={e => say({ [key]: e.target.valueAsNumber })} />
    </label>
  )
  const unknown = KINDS.flatMap(([k]) => unknownWords(value.words[k]))
  return (
    <details className="max-h-72 shrink-0 overflow-y-auto text-sm">
      <summary>Announcements ({value.how === "off" ? "off" : value.how === "text" ? "shown" : "shown and spoken"})</summary>
      <div className="flex flex-wrap items-end gap-2 py-1">
        <label className="flex flex-col gap-1 text-xs text-muted">Announce passes
          <select className={field} value={value.how} onChange={e => onChange({ ...value, how: e.target.value as How })}>
            <option value="off">Off</option>
            <option value="text">On the page</option>
            <option value="speech">On the page and aloud</option>
          </select>
        </label>
        <label className="flex flex-col gap-1 text-xs text-muted">Minutes before
          <input type="number" className={`${field} w-20`} min={0} max={60} value={value.leadMin} onChange={e => {
            const v = e.target.valueAsNumber
            if (v >= 0 && v <= 60) onChange({ ...value, leadMin: v })
          }} />
        </label>
        <Button size="sm" variant="outline" onClick={() => setTested(onTest())}>Test</Button>
      </div>
      {tested && <p role="status" className="py-1">{tested}</p>}
      {value.how === "speech" && (voices.length === 0 ? <p className="py-1">This device offers no voice of its own, so passes are only shown.</p> : (
        <div className="flex flex-wrap items-end gap-2 py-1">
          <label className="flex min-w-0 flex-col gap-1 text-xs text-muted">Voice
            <select className={`${field} max-w-full`} value={speech.voice} onChange={e => say({ voice: e.target.value })}>
              <option value="">The one that fits the words</option>
              {[...new Set([...voices, speech.voice])].filter(Boolean).map(n => <option key={n} value={n}>{voices.includes(n) ? n : `${n} (not found)`}</option>)}
            </select>
          </label>
          <label className="flex flex-col gap-1 text-xs text-muted">Partners' calls
            <select className={field} value={speech.spelling} onChange={e => say({ spelling: e.target.value as Speech["spelling"] })}>
              {SPELLINGS.map(([id, name]) => <option key={id} value={id}>{name}</option>)}
            </select>
          </label>
          {slider("Speed", "rate")}{slider("Pitch", "pitch")}{slider("Volume", "volume")}
          <p className="w-full text-xs text-muted">Speech plays on this device's usual sound output. Make sure that it is not the radio's.</p>
        </div>
      ))}
      {KINDS.map(([kind, label]) => (
        <label key={kind} className="flex flex-col gap-1 py-1 text-xs text-muted">{label}
          <input className={`${field} w-full`} maxLength={200} value={value.words[kind]} onChange={e => onChange({ ...value, words: { ...value.words, [kind]: e.target.value } })} />
        </label>
      ))}
      {unknown.length > 0 && <p role="alert" className="text-xs text-amber">Not known: {unknown.join(" ")}</p>}
      <p className="text-xs text-muted">Leave a line empty to say nothing. You can use {PLACEHOLDERS.join(" ")}.</p>
      <Button size="sm" variant="ghost" onClick={() => onChange({ ...value, words: DEFAULT_ANNOUNCE.words })}>Reset announcement text</Button>
      {push}
      {log.length > 0 && <ul aria-label="Said so far" className="border-t border-line pt-1 text-xs">{log.map((line, i) => <li key={log.length - i}>{line}</li>)}</ul>}
    </details>
  )
}
