import { clampView, MapView, project, StationList, WHOLE_MAP, type StationRow } from "@fathom/map"
import { Button } from "@fathom/ui"
import { useEffect, useMemo, useState, type MouseEvent } from "react"
import type { Row, QslSource } from "./api.ts"
import { activationNote } from "./activations.ts"
import { spotKey, type SpotRow } from "./bus.ts"
import type { SortBy } from "./columns.ts"
import type { RosterRow } from "./rules.ts"
import { logMap } from "./map.ts"

type Props = {
  contacts: Row[]
  spots: RosterRow[]
  tuned: (spot: RosterRow) => boolean
  onMenu: (e: MouseEvent, i: number, cell: SortBy) => void
  home?: string | null
  sources: QslSource[]
  selectedSpot: string | null
  /** A spot to bring to the middle. A new `at` does it again. */
  center: { key: string; at: number } | null
  onSpot: (key: string | null) => void
  onDraft: (spot: SpotRow) => void
  onContact: (id: number) => void
}

const layers = { worked: "Worked only", confirmed: "Confirmed", spots: "Spots" }
const projection = { kind: "mercator" } as const

export function LogMap({ contacts, spots, home, sources, tuned, onMenu, selectedSpot, center, onSpot, onDraft, onContact }: Props) {
  const [hidden, setHidden] = useState(new Set<string>())
  const [contact, setContact] = useState<string | null>(null)
  const minute = Math.floor(Date.now() / 60000)
  const utc = useMemo(() => new Date(minute * 60000), [minute])
  const policy = sources.join(",")
  const data = useMemo(() => logMap(contacts, spots, sources, home, Date.now()), [contacts, spots, policy, home, minute])
  const rows = data.rows.filter(row => !hidden.has(row.observation.layer))
  const selected = rows.find(({ observation: o }) => o.sourceId === (o.layer === "spots" ? selectedSpot : contact))
  const spot = selected?.observation.layer === "spots" ? spots.find(s => spotKey(s) === selectedSpot) : undefined
  const [view, setView] = useState(WHOLE_MAP)
  const middle = (row: StationRow) => {
    const at = row.location.kind === "unknown" ? undefined : project(projection, row.location.position)
    // Never zoom out, so a view the operator chose stays as close.
    if (at) setView((now) => clampView({ center: at, zoom: Math.max(now.zoom, 4) }))
  }
  const [opened] = useState(Date.now)
  useEffect(() => {
    // One from before the map was opened is over.
    const row = center && center.at >= opened && data.rows.find(({ observation: o }) => o.layer === "spots" && o.sourceId === center.key)
    if (row) middle(row)
    // Only a new request moves the map, not each new spot.
  }, [center])
  const select = ({ observation: o }: StationRow) => {
    setContact(o.layer === "spots" ? null : o.sourceId)
    onSpot(o.layer === "spots" ? o.sourceId : null)
  }
  return (
    <section data-log-map aria-label="Offline log map" className="flex min-h-0 min-w-0 flex-1 flex-col gap-2 overflow-auto p-3">
      <div className="flex flex-wrap items-center gap-4 text-sm">
        <h2 className="font-medium">Offline map</h2>
        {Object.entries(layers).map(([id, name]) => (
          <label key={id} className="flex items-center gap-1">
            <input type="checkbox" checked={!hidden.has(id)} onChange={e => {
              const next = new Set(hidden)
              if (e.target.checked) next.delete(id)
              else next.add(id)
              setHidden(next)
            }} />
            {name} ({data.rows.filter(row => row.observation.layer === id).length})
          </label>
        ))}
        <span className="text-xs text-muted">Current log results (up to 200) and filtered spots · {data.home ? `Home ${home}` : "Set a profile grid for range and bearing"}</span>
      </div>
      <div className="grid min-h-0 flex-1 gap-4 lg:grid-cols-[minmax(0,1fr)_32rem]">
        <div className="min-h-60 overflow-auto">
          <MapView className="mx-auto max-w-[60vh]" rows={rows} projection={projection} view={view} onViewChange={setView} utc={utc} home={data.home} selectedKey={selected?.key} onSelect={select} />
        </div>
        <div className="flex min-h-48 min-w-0 flex-col gap-2">
          <div aria-live="polite" className="flex flex-wrap items-center gap-2 text-sm">
            {selected ? (
              <>
                <span className="font-mono">{selected.observation.label}</span>
                <span>{layers[selected.observation.layer as keyof typeof layers]} · {selected.observation.source}</span>
                {selected.observedAt !== undefined && <span>{new Date(selected.observedAt).toISOString().slice(0,16).replace("T"," ")} UTC</span>}
                {spot && (
                  <span className="text-muted">
                    {[
                      spot.entity,
                      ...spot.activations.map((a) => [a.reference ?? a.program, a.name, activationNote(a)].filter(Boolean).join(" ")),
                      ...spot.watched, ...spot.needs,
                    ].filter(Boolean).join(" · ")}
                  </span>
                )}
                {selected.location.kind !== "unknown" && <Button size="sm" variant="ghost" onClick={() => middle(selected)}>Center</Button>}
                {spot && tuned(spot) && <span className="text-amber">Tuned</span>}
                {spot ? <><Button size="sm" onClick={() => onDraft(spot)}>Draft</Button>
                  <Button size="sm" variant="ghost" aria-haspopup="menu" onClick={(e) => onMenu(e, spots.indexOf(spot), "call")}>Actions…</Button></>
                  : contact && <Button size="sm" onClick={() => onContact(Number(contact))}>Open contact</Button>}
              </>
            ) : "Select a grid or station to review it."}
            {view.zoom > 1 && <Button size="sm" variant="ghost" onClick={() => setView(WHOLE_MAP)}>Whole map</Button>}
          </div>
          <StationList rows={rows} selectedKey={selected?.key} onSelect={select} label="Log contacts and spots" className="min-h-0" />
        </div>
      </div>
    </section>
  )
}
