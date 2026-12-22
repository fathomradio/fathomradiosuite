import { Button } from "@fathom/ui"
import { useEffect, useRef, useState } from "react"
import type { Source, SourceReport } from "./sources.ts"

const days = (seconds: number) => (seconds / 86400).toFixed(1)

/** Every source of orbital elements, with its age and what is used of it. */
export function Sources({ sources, reports, now, field, edit, onChange, onPaste }: {
  sources: readonly Source[]
  /** By source name. A source that is off has none. */
  reports: ReadonlyMap<string, SourceReport>
  now: number
  field: string
  /** Elements to edit, put into the box below. A new object each time. */
  edit: { name: string; text: string } | null
  onChange: (next: Source[]) => void
  /** Returns why the text was not used, or an empty string. */
  onPaste: (name: string, text: string) => string
}) {
  const [name, setName] = useState("")
  const [text, setText] = useState("")
  const [said, setSaid] = useState("")
  const [open, setOpen] = useState(false)
  const box = useRef<HTMLTextAreaElement>(null)
  useEffect(() => {
    if (!edit) return
    setName(edit.name)
    setText(edit.text)
    setSaid("")
    setOpen(true)
    // After the panel has opened.
    const timer = setTimeout(() => box.current?.focus())
    return () => clearTimeout(timer)
  }, [edit])
  const change = (which: string, next: Source | null) => onChange(sources.flatMap(s => s.name !== which ? [s] : next ? [next] : []))
  return (
    <details className="max-h-96 shrink-0 overflow-y-auto text-sm" open={open} onToggle={e => setOpen(e.currentTarget.open)}>
      <summary>Elements ({sources.filter(s => s.on).length})</summary>
      <ul>
        {sources.map(s => {
          const r = reports.get(s.name)
          return (
            <li key={s.name} className="border-b border-line py-1">
              <div className="flex items-center gap-2">
                <label className="flex min-w-0 flex-1 items-center gap-2">
                  <input type="checkbox" checked={s.on} onChange={e => change(s.name, { ...s, on: e.target.checked })} />
                  <span className="min-w-0 break-words font-medium">{s.name}</span>
                </label>
                {s.text.length <= 20000 && <Button size="sm" variant="ghost" aria-label={`Edit ${s.name}`} onClick={() => { setName(s.name); setText(s.text) }}>Edit</Button>}
                <Button size="sm" variant="ghost" aria-label={`Remove ${s.name}`} onClick={() => change(s.name, null)}>Remove</Button>
              </div>
              <p className="text-xs text-muted">
                {!r ? "Not used" : `${r.used} of ${r.read} used`}
                {r && r.oldest !== null && r.newest !== null && `, ${days(now - r.newest)}${r.read > 1 ? ` to ${days(now - r.oldest)}` : ""} days old`}
              </p>
              <label className="flex items-center gap-2 text-xs">
                <input type="checkbox" checked={s.first} onChange={e => change(s.name, { ...s, first: e.target.checked })} /> Use these even when others are newer
              </label>
            </li>
          )
        })}
      </ul>
      <label className="flex flex-col gap-1 py-1 text-xs text-muted">Paste or edit elements (TLE, OMM JSON or OMM CSV)
        <textarea ref={box} rows={text.includes("\n") ? 8 : 3} className="rounded-md border border-line bg-abyss px-2 py-1 font-mono text-xs" value={text} spellCheck={false} onChange={e => setText(e.target.value)} />
      </label>
      <div className="flex flex-wrap items-end gap-2">
        <label className="flex flex-col gap-1 text-xs text-muted">Name (optional)
          <input className={`${field} w-40`} maxLength={60} value={name} onChange={e => setName(e.target.value)} />
        </label>
        <Button size="sm" variant="outline" disabled={!text.trim()} onClick={() => {
          const wrong = onPaste(name, text)
          setSaid(wrong)
          if (!wrong) {
            setText("")
            setName("")
          }
        }}>{sources.some(s => s.name === name.trim()) ? "Save elements" : "Add elements"}</Button>
      </div>
      {said && <p role="alert" className="py-1 text-amber">{said}</p>}
      <p className="py-1 text-xs text-muted">When sources have the same satellite, the newest elements are used.</p>
    </details>
  )
}
