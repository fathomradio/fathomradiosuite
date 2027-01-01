import { useEffect, useMemo, useState } from "react"
import { Button, cn } from "@fathom/ui"
import { buildStationList, clampView, DEFAULT_DISPLAY, describeLocalTime, DisplayPanel, fitView, formatAge, formatBearing, formatDistance, inspectCell, MapControls, MapView, parseDisplay, placeAt, project, projectionChoiceId, projectionChoices, ProjectionSwitch, toLocator, WHOLE_MAP, type LatLon, type MapDisplay, type StationRow } from "@fathom/map"

import { FIELD } from "./Layer.tsx"
import { Picture } from "./pictures.tsx"
import type { Settings } from "./settings.ts"
import { AGES_MIN, ageText, observation, placeFacts, recent, summary, telemetryFacts, wayText, weatherFacts, type Fact, type Stations } from "./stations.ts"

const DISPLAY_KEY = "fathom.digital.map"
/** Grid lines only when asked for, since a local map is mostly inside one square. */
const readDisplay = (): MapDisplay => {
  const kept = localStorage.getItem(DISPLAY_KEY)
  return kept ? parseDisplay(kept) : { ...DEFAULT_DISPLAY, night: { ...DEFAULT_DISPLAY.night, on: false } }
}

/** The packet stations heard, on a map and in a list. It asks nobody and sends nothing. */
export function StationsPanel({ stations, home, settings, onSettings, onMessage, onClear }: {
  stations: Stations
  home: LatLon | undefined
  settings: Settings
  onSettings: (change: Partial<Settings>) => void
  onMessage: (call: string) => void
  onClear: () => void
}) {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 5000)
    return () => clearInterval(timer)
  }, [])
  const [find, setFind] = useState("")
  const [selected, setSelected] = useState<string>()
  const [view, setView] = useState(WHOLE_MAP)
  const projection = projectionChoices(home).find((c) => c.id === settings.mapProjection)?.projection ?? { kind: "mercator" as const }
  const [display, setDisplay] = useState(readDisplay)
  /** The controls lie over the map and let it show through. */
  const [overMap, setOverMap] = useState(false)
  const wanted = find.trim().toUpperCase()
  const shown = useMemo(
    () => recent(stations, settings.mapMinutes, now).filter(([, s]) => !wanted || `${s.name} ${s.reported_by ?? ""} ${summary(s)}`.toUpperCase().includes(wanted)).reverse(),
    [stations, settings.mapMinutes, now, wanted],
  )
  const rows = useMemo(() => buildStationList(shown.map(([key, s]) => observation(key, s)), { home, now }), [shown, home, now])
  const byKey = new Map(rows.map((row) => [row.observation.sourceId, row]))
  /** The square that was clicked, and who is in it. */
  const [square, setSquare] = useState<string>()
  const precision = display.cells.precision
  const inspected = square ? inspectCell(square, [], { home, precision }) : undefined
  const inside = inspected ? rows.filter(({ location: l }) => l.kind !== "unknown" && toLocator(l.position, (precision / 2) as 1 | 2 | 3) === inspected.locator) : []
  const around = inspected && placeAt(inspected.center)
  const chosen = selected !== undefined ? stations.get(selected) : undefined
  const there = chosen?.place ? placeAt(chosen.place) : undefined
  const local = there && describeLocalTime(there.zone, new Date(now))
  const units = settings.units
  const unit = units === "imperial" ? "mi" : "km"
  const at = (row: StationRow) => (row.location.kind === "unknown" ? undefined : project(projection, row.location.position))
  const middle = (key: string) => {
    const point = byKey.has(key) ? at(byKey.get(key)!) : undefined
    if (point) setView((v) => clampView({ center: point, zoom: Math.max(v.zoom, 32) }))
  }
  const fit = () => {
    const next = fitView(projection, rows.flatMap((r) => (r.location.kind === "unknown" ? [] : [r.location.position])))
    if (next) setView(next)
  }
  // The first stations heard are looked at closely, later ones leave the view alone.
  const [fitted, setFitted] = useState(false)
  useEffect(() => {
    if (fitted || !rows.some(at)) return
    setFitted(true)
    fit()
  }, [rows, fitted])
  const facts = (title: string, heardMs: number, list: Fact[]) => (
    <div>
      <h4 className="text-xs text-muted">{title}, {formatAge(Math.max(0, now - heardMs) / 1000)} ago</h4>
      <dl className="grid grid-cols-[auto_1fr] gap-x-3 text-sm">
        {list.map(([name, value], n) => <div key={n} className="contents"><dt className="text-muted">{name}</dt><dd className="break-words select-text">{value}</dd></div>)}
      </dl>
    </div>
  )
  const controls = (
    <>
      <ProjectionSwitch projection={projection} home={home} onChange={(p) => {
        onSettings({ mapProjection: projectionChoiceId(p) })
        setView(WHOLE_MAP)
      }} />
      <DisplayPanel display={display} home={!!home} distanceUnit={unit} layers={{ aprs: "Stations" }} onChange={(d) => {
        setDisplay(d)
        localStorage.setItem(DISPLAY_KEY, JSON.stringify(d))
      }} />
    </>
  )
  return (
    <>
      <div className="flex flex-wrap items-center gap-2 text-sm">
        <input type="search" aria-label="Search stations" placeholder="Search" className={cn(FIELD, "w-36")} value={find} onChange={(e) => setFind(e.target.value)} />
        <select aria-label="Heard" className={FIELD} value={settings.mapMinutes} onChange={(e) => onSettings({ mapMinutes: Number(e.target.value) })}>
          {AGES_MIN.map((m) => <option key={m} value={m}>{ageText(m)}</option>)}
        </select>
        <select aria-label="Units" className={FIELD} value={units} onChange={(e) => onSettings({ units: e.target.value === "imperial" ? "imperial" : "metric" })}>
          <option value="metric">Metric</option>
          <option value="imperial">Miles, feet, °F</option>
        </select>
        <Button size="sm" variant="outline" disabled={!rows.some(at)} onClick={fit}>Show all</Button>
        <Button size="sm" variant="ghost" disabled={!stations.size} onClick={onClear}>Clear</Button>
        <span role="status" className="ml-auto text-xs text-muted">{shown.length} of {stations.size}</span>
      </div>
      <div className="grid gap-4 min-[900px]:grid-cols-[minmax(0,1fr)_20rem]">
        <div className={cn("relative min-w-0", overMap && "min-h-96")}>
          {overMap && <MapControls onClose={() => setOverMap(false)}>{controls}</MapControls>}
          <MapView
            className="mx-auto w-full max-w-[70vh]" label="Map of packet stations" rows={rows} projection={projection} home={home} distanceUnit={unit} picture={(row) => <Picture name={stations.get(row.observation.sourceId)?.place?.symbol_name ?? null} />} display={display} utc={new Date(now)} view={view} onViewChange={setView}
            onInspectCell={setSquare} cellPrecision={precision}
            selectedKey={selected === undefined ? undefined : byKey.get(selected)?.key} onSelect={(row) => setSelected(row.observation.sourceId)}
          />
          {!overMap && (
            <details className="text-sm">
              <summary className="cursor-pointer text-muted">Display</summary>
              <div className="flex flex-col gap-3 pt-2">
                <Button size="sm" variant="ghost" className="self-start" onClick={() => setOverMap(true)}>Overlay on map</Button>
                {controls}
              </div>
            </details>
          )}
          {!home && <p className="pt-2 text-xs text-muted">Enter your grid square in Settings to see range and bearing.</p>}
        </div>
        <div className="flex min-w-0 flex-col gap-3">
          {chosen && selected !== undefined && (
            <section aria-label={chosen.name} className="flex flex-col gap-2 rounded-md border border-line p-3">
              <h3 className="font-mono font-semibold break-words select-text">{chosen.name}</h3>
              <div className="-ml-3 flex items-center gap-1">
                {chosen.place && <Button size="sm" variant="ghost" onClick={() => middle(selected)}>Center</Button>}
                {chosen.what === "station" && <Button size="sm" variant="ghost" title="Write an APRS message to this station" onClick={() => onMessage(chosen.name)}>Message</Button>}
                <Button size="sm" variant="ghost" onClick={() => setSelected(undefined)}>Close</Button>
              </div>
              <p className="text-sm break-words select-text">{summary(chosen)}</p>
              {chosen.status && chosen.status !== chosen.place?.comment && chosen.place?.comment && <p className="text-sm break-words select-text">Status: {chosen.status}</p>}
              {chosen.place ? facts("Position", chosen.place.heard_ms, placeFacts(chosen.place, units)) : <p className="text-sm text-muted">No position received.</p>}
              {local && <p className="text-sm text-muted">Local time {local}</p>}
              {chosen.weather && facts("Weather", chosen.weather.heard_ms, weatherFacts(chosen.weather, units))}
              {chosen.telemetry && facts(`Telemetry ${chosen.telemetry.sequence}`, chosen.telemetry.heard_ms, telemetryFacts(chosen.telemetry))}
              <p className="text-xs text-muted">{wayText(chosen.path)}{chosen.path.length ? `, path ${chosen.path.join(",")}` : ""}. {chosen.reports} {chosen.reports === 1 ? "report" : "reports"}{chosen.copies ? ` and ${chosen.copies} repeated` : ""} since {new Date(chosen.first_heard_ms).toISOString().slice(0, 16).replace("T", " ")} UTC</p>
            </section>
          )}
          {inspected && (
            <section aria-label={`Grid ${inspected.locator}`} className="flex flex-col gap-1 rounded-md border border-line p-3 text-sm select-text">
              <div className="flex items-center gap-2">
                <h3 className="font-mono font-semibold">{inspected.locator}</h3>
                {inspected.distanceKm !== undefined && <span className="text-xs text-muted">{formatDistance(inspected.distanceKm, unit)} {formatBearing(inspected.bearing, inspected.bearingUndefined)}</span>}
                <Button size="sm" variant="ghost" className="ml-auto" onClick={() => setSquare(undefined)}>Close</Button>
              </div>
              {around?.country && <p>{[around.state?.name, around.country.name].filter(Boolean).join(", ")}</p>}
              {around && <p className="text-xs text-muted">Local time {describeLocalTime(around.zone, new Date(now))}</p>}
              {inside.length ? (
                <div className="flex flex-wrap gap-1">{inside.map(({ observation: o }) => <Button key={o.sourceId} size="sm" variant="ghost" className="font-mono" onClick={() => setSelected(o.sourceId)}>{o.label}</Button>)}</div>
              ) : <p className="text-xs text-muted">No listed station is here.</p>}
            </section>
          )}
          {!shown.length && <p className="text-sm text-muted">{stations.size ? "No station matches the filters." : "No packet station heard yet. Choose Packet 1200 or Packet 300 and press Start listening, or turn on Listen for messages under Mail."}</p>}
          <ul aria-label="Stations" className="flex max-h-[60vh] flex-col overflow-y-auto">
            {shown.map(([key, s]) => {
              const row = byKey.get(key)
              const where = row?.distanceKm !== undefined ? `${formatDistance(row.distanceKm, unit)} ${formatBearing(row.bearing, row.bearingUndefined)}` : s.place ? "" : "no position"
              return (
                <li key={key}>
                  <button type="button" aria-pressed={key === selected} className={cn("w-full border-l-2 border-transparent px-2 py-1 text-left text-sm hover:bg-wash", key === selected && "border-foam bg-wash")} onClick={() => setSelected(key)}>
                    <span className="flex gap-2">
                      <span className="mr-auto min-w-0 truncate font-mono">{s.name}</span>
                      <span className="text-xs whitespace-nowrap text-muted">{where}</span>
                      <span className="w-[6ch] text-right text-xs whitespace-nowrap text-muted">{formatAge(Math.max(0, now - s.last_heard_ms) / 1000)}</span>
                    </span>
                    <span className="block truncate text-xs text-muted">{summary(s)}</span>
                  </button>
                </li>
              )
            })}
          </ul>
        </div>
      </div>
    </>
  )
}
