import { CELL_LABELS, describePrecision, type CellInspection } from "./cells.ts"
import { describeLocalTime, placeAt, TIMEZONES_ATTRIBUTION } from "./places.ts"
import { formatAge, formatBearing, formatDistance } from "./stations.ts"

export interface CellCardProps {
  /** From `inspectCell`: a populated or an empty cell. */
  inspection: CellInspection
  distanceUnit?: "km" | "mi"
  /** Show the country, the state and the local time at the centre, at this time. */
  now?: Date
  /**
   * Look up a station by its label, such as a callsign. The app decides
   * where; the card fetches nothing. Omit to show labels as plain text.
   */
  onLookup?: (label: string) => void
  /** Show a "Detach" button; the app moves the card into its own panel. */
  onDetach?: () => void
  /** Show a "Close" button. */
  onClose?: () => void
  className?: string
}

/**
 * What is in a Maidenhead cell, as selectable text: its locator and
 * precision, centre, range and bearing from home, log and live status, and
 * every station that counts in it. An empty cell shows the same geography.
 */
export function CellCard({ inspection, distanceUnit = "km", now, onLookup, onDetach, onClose, className }: CellCardProps) {
  const { cell } = inspection
  const status = [
    cell?.home ? CELL_LABELS.home : undefined,
    cell?.log ? CELL_LABELS[cell.log] : undefined,
    cell?.live ? CELL_LABELS[cell.live] : undefined,
  ].filter(Boolean)
  const place = now && placeAt(inspection.center)
  const coarser = cell && cell.locator !== inspection.locator
  return (
    <section
      className={["select-text", className].filter(Boolean).join(" ")}
      aria-label={`Grid ${inspection.locator}`}
    >
      <header className="flex items-baseline gap-2">
        <h3 className="text-sm font-medium">{inspection.locator}</h3>
        <span className="text-xs text-muted">{inspection.precision}-character cell</span>
        <span className="ml-auto flex gap-1">
          {onDetach ? (
            <button type="button" className="text-xs" onClick={onDetach}>
              Detach
            </button>
          ) : null}
          {onClose ? (
            <button type="button" className="text-xs" onClick={onClose} aria-label="Close cell card">
              Close
            </button>
          ) : null}
        </span>
      </header>
      <dl className="grid grid-cols-[auto_1fr] gap-x-3 text-xs tabular-nums">
        <dt className="text-muted">Center</dt>
        <dd>
          {inspection.center.lat.toFixed(3)}, {inspection.center.lon.toFixed(3)}
        </dd>
        {inspection.distanceKm !== undefined ? (
          <>
            <dt className="text-muted">From home</dt>
            <dd>
              {formatDistance(inspection.distanceKm, distanceUnit)} ·{" "}
              {formatBearing(inspection.bearing, inspection.bearingUndefined)}
            </dd>
          </>
        ) : null}
        {place ? (
          <>
            {place.country ? (
              <>
                <dt className="text-muted">Country</dt>
                <dd>{place.state ? `${place.state.name}, ${place.country.name}` : place.country.name}</dd>
              </>
            ) : null}
            <dt className="text-muted">Local time</dt>
            <dd>{describeLocalTime(place.zone, now)}</dd>
          </>
        ) : null}
        <dt className="text-muted">Status</dt>
        <dd>{status.length ? status.join(", ") : "not worked or heard"}</dd>
      </dl>
      {place && place.zone.kind === "listed" ? <p className="text-xs text-muted">{TIMEZONES_ATTRIBUTION}</p> : null}
      {coarser ? (
        <p className="text-xs text-muted">
          These stations gave only {cell.locator}, which contains {inspection.locator}.
        </p>
      ) : null}
      {cell?.stations.length ? (
        <ul className="mt-1 text-xs tabular-nums" aria-label={`Stations in ${cell.locator}`}>
          {cell.stations.map((s) => (
            <li key={s.key} className="flex flex-wrap gap-x-2">
              {onLookup ? (
                <button type="button" className="font-medium underline" onClick={() => onLookup(s.label)}>
                  {s.label}
                </button>
              ) : (
                <span className="font-medium">{s.label}</span>
              )}
              <span>{CELL_LABELS[s.status]}</span>
              <span className="text-muted">{formatAge(s.ageSeconds)}</span>
              <span className="text-muted">{describePrecision(s.precision)}</span>
              {s.predicted ? <span className="text-muted">predicted</span> : null}
              {s.estimated ? <span className="text-muted">approximate position</span> : null}
              {s.source ? <span className="text-muted">from {s.source}</span> : null}
            </li>
          ))}
        </ul>
      ) : null}
    </section>
  )
}
