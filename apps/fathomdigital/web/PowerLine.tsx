import { useEffect, useState } from "react"
import { Button, cn } from "@fathom/ui"
import type { Backend, Power } from "./api.ts"
import { FIELD } from "./Layer.tsx"
import { percentOf } from "./settings.ts"

/** The radio's power and how the station keys it. It is set only with the button. */
export function PowerLine({ backend, busy }: { backend: Pick<Backend, "radioPower">; busy: boolean }) {
  const [power, setPower] = useState<Power | null>(null)
  const [typed, setTyped] = useState("")
  const [asking, setAsking] = useState(true)
  const ask = (percent: number | null) => {
    setAsking(true)
    return backend.radioPower(percent).then((seen) => {
      setPower(seen)
      if (!seen.problem) setTyped("")
    }, (e) => setPower({ problem: String(e) })).finally(() => setAsking(false))
  }
  // Reading it changes nothing.
  useEffect(() => void ask(null), [backend])
  const wanted = percentOf(typed)
  return (
    <form aria-label="Power" className="flex flex-wrap items-center gap-2 text-xs" onSubmit={(e) => {
      e.preventDefault()
      if (wanted !== null && !busy && !asking) void ask(wanted)
    }}>
      <span>Power {power?.percent !== undefined ? `${power.percent} %` : "–"}</span>
      <input aria-label="Power in percent" placeholder="%" inputMode="numeric" title="Percent of the most that the radio gives on this band" className={cn(FIELD, "w-14 font-mono")} value={typed} aria-invalid={typed !== "" && wanted === null} onChange={(e) => setTyped(e.target.value)} />
      <Button size="sm" variant="outline" type="submit" disabled={wanted === null || busy || asking}>Set</Button>
      <Button size="sm" variant="ghost" type="button" disabled={busy || asking} onClick={() => ask(null)}>Refresh power reading</Button>
      <span role="status" className={cn("basis-full", power?.problem ? "text-amber" : "text-muted")}>
        {power?.problem || (asking ? "Asking the radio…" : power?.keyed_by ? `The station controls the transmitter through ${power.keyed_by}. Change that on the Station page` : "The station does not key the radio")}
      </span>
    </form>
  )
}
