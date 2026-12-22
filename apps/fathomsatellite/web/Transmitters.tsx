import { Button } from "@fathom/ui"
import { bandText, KINDS, middle, parseRanges, type Transmitter, type Wish } from "./transmitters.ts"

/** What the selected satellite is published to send and hear. */
export function Transmitters({ list, credit, onListen }: { list: readonly Transmitter[]; credit: string; onListen: (hz: number) => void }) {
  return (
    <details className="text-sm" open>
      <summary className="font-medium">Transmitters ({list.length})</summary>
      <ul>
        {list.map((t, i) => (
          <li key={i} className="border-b border-line py-1">
            <div className="flex items-start justify-between gap-2">
              <span className="min-w-0 break-words">{t.description || KINDS[t.kind]}</span>
              {t.downlink && <Button size="sm" variant="ghost" aria-label={`Listen to ${t.description || KINDS[t.kind]} at ${bandText(t.downlink)}`} onClick={() => onListen(middle(t.downlink!))}>Listen</Button>}
            </div>
            <p className="text-xs text-muted">
              {[KINDS[t.kind], t.mode && t.mode.toLowerCase() !== t.kind ? t.mode : "", t.baud ? `${t.baud} baud` : "", t.unconfirmed ? "not confirmed" : "", t.updated && `noted ${t.updated}`].filter(Boolean).join(", ")}
            </p>
            {t.downlink && <p className="font-mono text-xs">Down {bandText(t.downlink)}</p>}
            {t.uplink && <p className="font-mono text-xs">Up {bandText(t.uplink)}{t.uplinkMode ? ` ${t.uplinkMode}` : ""}{t.inverting ? ", inverting" : ""}</p>}
          </li>
        ))}
      </ul>
      <p className="py-1 text-xs text-muted">Published frequencies at the satellite, not corrected for Doppler. Check the schedule and rules of a satellite before you use its uplink. {credit}</p>
    </details>
  )
}

/** Choose satellites by what they offer. */
export function WishList({ wish, known, field, onChange }: { wish: Wish; known: boolean; field: string; onChange: (wish: Wish) => void }) {
  if (!known) return <p className="py-1 text-xs text-muted">Choosing by FM, linear, digital or SSTV needs transmitter data. Turn it on under Downloads.</p>
  const wrong = parseRanges(wish.receive) === null
  return (
    <div className="flex flex-col gap-2 py-1">
      <label className="flex flex-col gap-1 text-xs text-muted">Kind
        <select className={field} value={wish.kind} onChange={e => onChange({ ...wish, kind: e.target.value as Wish["kind"] })}>
          <option value="any">Any</option>
          {Object.entries(KINDS).filter(([k]) => k !== "other").map(([k, name]) => <option key={k} value={k}>{name}</option>)}
        </select>
      </label>
      <label className="flex items-center gap-1"><input type="checkbox" checked={wish.uplink} onChange={e => onChange({ ...wish, uplink: e.target.checked })} /> With an uplink</label>
      <label className="flex flex-col gap-1 text-xs text-muted">Your receiver covers, MHz
        <input className={`${field} font-mono`} value={wish.receive} maxLength={200} placeholder="144-148, 420-450" aria-invalid={wrong} spellCheck={false} onChange={e => onChange({ ...wish, receive: e.target.value })} />
      </label>
      {wrong && <p className="text-xs text-amber">Write ranges such as 144-148, 420-450. All are shown until then.</p>}
    </div>
  )
}
