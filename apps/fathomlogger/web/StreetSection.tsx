import { StreetPanel } from "@fathom/map"
import type { StreetChoice } from "@fathom/map/streets"
import { Button } from "@fathom/ui"
import { useCallback, useEffect, useState } from "react"

import type { Backend, StreetBounds, StreetEnd, StreetStore } from "./api.ts"
import { areaText, endText, megabytes } from "./streets.ts"

type Props = {
  backend: Pick<Backend, "streets" | "keepStreets" | "completeStreets" | "stopStreets" | "forgetStreets">
  choice: StreetChoice
  onChange: (choice: StreetChoice) => void
  home: boolean
  offline: boolean
  /** What the map shows. */
  bounds: StreetBounds | undefined
}

const FIELD = "bg-transparent border border-line rounded px-1 py-0.5"
const LOOK_MS = 1_000

/** The switch of the street map, how it looks, and the areas kept for use without internet. */
export function StreetSection({ backend, choice, onChange, home, offline, bounds }: Props) {
  const [store, setStore] = useState<StreetStore | null>(null)
  const [name, setName] = useState("")
  const [busy, setBusy] = useState(false)
  const [said, setSaid] = useState("")
  const look = useCallback(() => backend.streets().then(setStore, (e) => setSaid(String(e))), [backend])
  const going = store?.going
  useEffect(() => void look(), [look, choice.on])
  useEffect(() => {
    if (!busy && !going) return
    const every = setInterval(look, LOOK_MS)
    return () => clearInterval(every)
  }, [busy, !going, look])
  const run = (what: () => Promise<StreetEnd>, of: string) => {
    setBusy(true)
    setSaid("")
    what().then((end) => { setSaid(endText(end, of)); if (!end.problem) setName("") }, (e) => setSaid(String(e))).finally(() => { setBusy(false); void look() })
  }
  const forget = (id: number | null) => void backend.forgetStreets(id).then(() => setSaid(""), (e) => setSaid(String(e))).finally(look)
  const wait = busy || !!going
  return (
    <fieldset className="flex flex-col gap-1 text-sm">
      <legend className="font-semibold">Street map, over the internet</legend>
      <label className="flex items-center gap-2"><input type="checkbox" checked={choice.on} onChange={(e) => onChange({ ...choice, on: e.target.checked })} />Show roads, towns and water</label>
      {choice.on && <StreetPanel className="pl-6" choice={choice} home={home} onChange={onChange} />}
      {(choice.on || !!store?.areas.length) && (
        <div role="group" aria-label="Areas kept for use without internet" className="flex flex-col gap-1 pl-6">
          <form className="flex flex-wrap items-center gap-1" onSubmit={(e) => {
            e.preventDefault()
            if (bounds && name.trim()) run(() => backend.keepStreets(name, bounds), name.trim())
          }}>
            <input aria-label="Name of the area" placeholder="Name of this area" maxLength={60} className={`${FIELD} w-36 min-w-0`} value={name} onChange={(e) => setName(e.target.value)} />
            <Button type="submit" size="sm" variant="outline" disabled={wait || offline || !bounds || !name.trim()} title={offline ? "FathomLogger is offline" : "Downloads what the map shows now, at most 50 MB"}>Keep for offline use</Button>
          </form>
          {going && (
            <p role="status" className="flex flex-wrap items-center gap-2 text-xs tabular-nums">
              {going.name}: {going.done} of {going.of} pieces, {megabytes(going.bytes)}
              <Button size="sm" variant="ghost" onClick={() => void backend.stopStreets()}>Stop</Button>
            </p>
          )}
          {said && <p role="status" className="text-xs text-amber">{said}</p>}
          {store?.areas.map((a) => (
            <div key={a.id} className="flex flex-wrap items-center gap-2 text-xs tabular-nums">
              <span className="font-medium">{a.name}</span><span className={a.have < a.of ? "text-amber" : "text-muted"}>{areaText(a)}</span>
              {a.have < a.of && !wait && <Button size="sm" variant="ghost" disabled={offline} onClick={() => run(() => backend.completeStreets(a.id), a.name)}>Get the missing pieces</Button>}
              <Button size="sm" variant="ghost" aria-label={`Remove ${a.name}`} disabled={wait} onClick={() => forget(a.id)}>Remove</Button>
            </div>
          ))}
          {!!store?.shown && (
            <p className="flex flex-wrap items-center gap-2 text-xs text-muted">Also kept from looking around: {megabytes(store.shown)}
              <Button size="sm" variant="ghost" disabled={wait} onClick={() => forget(null)}>Clear</Button>
            </p>
          )}
        </div>
      )}
      <p className="text-xs text-muted">From OpenFreeMap, which can see the area you look at. Move the map to an area and zoom in before you keep it.</p>
    </fieldset>
  )
}
