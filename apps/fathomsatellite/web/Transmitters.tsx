import { Button } from "@fathom/ui"
import { bandText, corrected, KINDS, middle, parseRanges, readerFor, toneIn, type Transmitter, type Wish } from "./transmitters.ts"

/** What the selected satellite is published to send and hear. */
export function Transmitters({ list, credit, rate, listening, onListen }: {
  list: readonly Transmitter[]
  credit: string
  /** How fast the satellite recedes, km/s, once its place is known. */
  rate: number | undefined
  /** The downlink in use, Hz. */
  listening: number | undefined
  onListen: (hz: number) => void
}) {
  return (
    <details className="text-sm" open>
      <summary className="font-medium">Transmitters ({list.length})</summary>
      <ul>
        {list.map((t, i) => (
          <li key={i} className={`border-b border-line py-1 ${t.downlink && middle(t.downlink) === listening ? "bg-wash" : ""}`}>
            <div className="flex items-start justify-between gap-2">
              <span className="min-w-0 break-words">{t.description || KINDS[t.kind]}</span>
              {t.downlink && <Button size="sm" variant="ghost" aria-label={`Select downlink ${t.description || KINDS[t.kind]} at ${bandText(t.downlink)}`} onClick={() => onListen(middle(t.downlink!))}>Select</Button>}
            </div>
            <p className="text-xs text-muted">
              {[KINDS[t.kind], t.mode && t.mode.toLowerCase() !== t.kind ? t.mode : "", t.baud ? `${t.baud} baud` : "", toneIn(t.description) ? `tone ${toneIn(t.description)!.toFixed(1)} Hz` : "", t.kind === "digital" && readerFor(t) ? `decode with ${readerFor(t)!.name}` : "", t.unconfirmed ? "not confirmed" : "", t.updated && `noted ${t.updated}`].filter(Boolean).join(", ")}
            </p>
            {t.downlink && <p className="font-mono text-xs">Down {bandText(t.downlink)}{rate !== undefined && <span className="block text-foam">tune to {corrected(t.downlink, rate, "down")}</span>}</p>}
            {t.uplink && <p className="font-mono text-xs">Up {bandText(t.uplink)}{t.uplinkMode ? ` ${t.uplinkMode}` : ""}{t.inverting ? ", inverting" : ""}{rate !== undefined && <span className="block text-foam">transmit on {corrected(t.uplink, rate, "up")}</span>}</p>}
          </li>
        ))}
      </ul>
      <p className="py-1 text-xs text-muted">Up is the uplink and Down the downlink, as published. The line below each is corrected for Doppler right now. Check the schedule and rules of a satellite before you use its uplink. {credit}</p>
    </details>
  )
}

/** Filter satellites by their transmitters. */
export function WishList({ wish, known, field, onChange }: { wish: Wish; known: boolean; field: string; onChange: (wish: Wish) => void }) {
  if (!known) return <p className="py-1 text-xs text-muted">To filter by FM, linear, digital or SSTV, download transmitter data in Settings, under Orbital data.</p>
  const wrong = parseRanges(wish.receive) === null || parseRanges(wish.transmit) === null
  const ranges = (key: "receive" | "transmit", label: string) => (
    <label className="flex flex-col gap-1 text-xs text-muted">{label}
      <input className={`${field} font-mono`} value={wish[key]} maxLength={200} placeholder="144-148, 420-450" aria-invalid={parseRanges(wish[key]) === null} spellCheck={false} onChange={e => onChange({ ...wish, [key]: e.target.value })} />
    </label>
  )
  return (
    <div className="flex flex-col gap-2 py-1">
      <label className="flex flex-col gap-1 text-xs text-muted">Type
        <select className={field} value={wish.kind} onChange={e => onChange({ ...wish, kind: e.target.value as Wish["kind"] })}>
          <option value="any">Any</option>
          {Object.entries(KINDS).filter(([k]) => k !== "other").map(([k, name]) => <option key={k} value={k}>{name}</option>)}
        </select>
      </label>
      <label className="flex items-center gap-1"><input type="checkbox" checked={wish.uplink} onChange={e => onChange({ ...wish, uplink: e.target.checked })} /> Has an uplink</label>
      {ranges("receive", "Receiver range, MHz")}
      {ranges("transmit", "Transmitter range, MHz")}
      {wrong && <p className="text-xs text-amber">Write ranges such as 144-148, 420-450. Until then, this filter is off.</p>}
    </div>
  )
}
