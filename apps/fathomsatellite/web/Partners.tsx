import { Button } from "@fathom/ui"
import { useState } from "react"
import { partnerLine, pastePartners, type Partner } from "./partners.ts"
import type { Settings } from "./settings.ts"

/** Sked partners, and how passes shared with them are treated. */
export function Partners({ settings, field, onChange }: {
  settings: Settings
  field: string
  onChange: (change: Partial<Settings>) => void
}) {
  const { partners } = settings
  const [text, setText] = useState("")
  const [said, setSaid] = useState("")
  const replace = (call: string, next: Partner | null) =>
    onChange({ partners: partners.flatMap(p => p.call !== call ? [p] : next ? [next] : []) })
  const add = () => {
    const { partners: next, bad } = pastePartners(partners, text)
    onChange({ partners: next })
    setText(bad.join("\n"))
    setSaid(bad.length ? `${bad.length === 1 ? "This line was" : "These lines were"} not used. Start with a call and a grid of four characters or more.` : "")
  }
  const mine = partnerLine({ call: settings.call || "YOURCALL", grid: settings.grid, heightM: settings.heightM, minElevation: settings.maskDeg, notes: "" })
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(mine)
      setSaid(`Copied: ${mine}`)
    } catch {
      setSaid(`Copy this line: ${mine}`)
    }
  }
  return (
    <details className="max-h-80 shrink-0 overflow-y-auto text-sm">
      <summary>Partners ({partners.filter(p => p.active).length})</summary>
      <ul>
        {partners.map(p => (
          <li key={p.call} className="flex items-center gap-2 py-1">
            <label className="flex min-w-0 flex-1 items-center gap-2">
              <input type="checkbox" checked={p.active} onChange={e => replace(p.call, { ...p, active: e.target.checked })} />
              <span className="min-w-0 break-words"><span className="font-mono font-medium">{p.call}</span> {p.grid}, {p.heightM} m, over {p.minElevation}°{p.notes && `, ${p.notes}`}</span>
            </label>
            <Button size="sm" variant="ghost" aria-label={`Remove ${p.call}`} onClick={() => replace(p.call, null)}>Remove</Button>
          </li>
        ))}
      </ul>
      <label className="flex flex-col gap-1 py-1 text-xs text-muted">Add or update, one on each line
        <textarea rows={2} className="rounded-md border border-line bg-abyss px-2 py-1 font-mono text-sm" value={text} placeholder="K1ABC FN31pr 120 ft 5° notes" onChange={e => setText(e.target.value)} />
      </label>
      <div className="flex flex-wrap items-end gap-2">
        <Button size="sm" variant="outline" disabled={!text.trim()} onClick={add}>Add</Button>
        <label className="flex flex-col gap-1 text-xs text-muted">Your call
          <input className={`${field} w-28 font-mono`} maxLength={15} value={settings.call} spellCheck={false} onChange={e => onChange({ call: e.target.value.toUpperCase().trim() })} />
        </label>
        <Button size="sm" variant="ghost" onClick={() => void copy()}>Copy my details</Button>
      </div>
      <p role="status" className="py-1">{said}</p>
      <div className="flex flex-wrap items-end gap-2">
        <label className="flex flex-col gap-1 text-xs text-muted">Shared for at least, min
          <input type="number" className={`${field} w-20`} min={0} max={30} value={settings.minShared} onChange={e => {
            const v = e.target.valueAsNumber
            if (v >= 0 && v <= 30) onChange({ minShared: v })
          }} />
        </label>
        <label className="flex flex-col gap-1 text-xs text-muted">Select by itself
          <select className={field} value={settings.pick} onChange={e => onChange({ pick: e.target.value as Settings["pick"] })}>
            <option value="next">The next pass</option>
            <option value="first">Shared passes first</option>
            <option value="only">Show only shared passes</option>
          </select>
        </label>
      </div>
      <label className="flex items-center gap-2 py-1">
        <input type="checkbox" checked={settings.stay} onChange={e => onChange({ stay: e.target.checked })} /> Stay with a satellite I chose after it sets
      </label>
    </details>
  )
}
