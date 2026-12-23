import { Button } from "@fathom/ui"
import { useEffect, useState, type ReactNode } from "react"
import { canSpeak, DEFAULT_ANNOUNCE, KINDS, PLACEHOLDERS, unknownWords, type Announce, type How } from "./announce.ts"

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
  const [voice, setVoice] = useState(canSpeak)
  useEffect(() => {
    if (typeof speechSynthesis === "undefined") return
    // Some systems list their voices only after a moment.
    const look = () => setVoice(canSpeak())
    speechSynthesis.addEventListener?.("voiceschanged", look)
    return () => speechSynthesis.removeEventListener?.("voiceschanged", look)
  }, [])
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
      {value.how === "speech" && !voice && <p className="py-1">This device offers no voice of its own, so passes are only shown.</p>}
      {KINDS.map(([kind, label]) => (
        <label key={kind} className="flex flex-col gap-1 py-1 text-xs text-muted">{label}
          <input className={`${field} w-full`} maxLength={200} value={value.words[kind]} onChange={e => onChange({ ...value, words: { ...value.words, [kind]: e.target.value } })} />
        </label>
      ))}
      {unknown.length > 0 && <p role="alert" className="text-xs text-amber">Not known: {unknown.join(" ")}</p>}
      <p className="text-xs text-muted">Leave a line empty to say nothing. You can use {PLACEHOLDERS.join(" ")}.</p>
      <Button size="sm" variant="ghost" onClick={() => onChange({ ...value, words: DEFAULT_ANNOUNCE.words })}>Use the first wording</Button>
      {push}
      {log.length > 0 && <ul aria-label="Said so far" className="border-t border-line pt-1 text-xs">{log.map((line, i) => <li key={log.length - i}>{line}</li>)}</ul>}
    </details>
  )
}
