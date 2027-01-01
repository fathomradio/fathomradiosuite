import { distanceText, type Units } from "@fathom/ui"
import { compass, type Position } from "./passes.ts"
import { corrected, KINDS, type Transmitter } from "./transmitters.ts"

const MOST = 6

/** A satellite under the pointer. Selecting it shows the same beside the map. */
export function SatelliteCard({ name, at, units, list }: { name: string; at: Position; units: Units; list: readonly Transmitter[] }) {
  return (
    <div aria-hidden="true" data-card className="pointer-events-none absolute left-2 top-2 z-10 max-w-xs rounded-md border border-line bg-panel p-2 text-xs">
      <p className="text-sm font-medium">{name}</p>
      <p>{Math.round(at.azimuth)}° {compass(at.azimuth)}, {at.elevation < 0 ? "below the horizon" : `${at.elevation.toFixed(1)}° elevation`}, {distanceText(at.rangeKm, units)}, {distanceText(at.altitudeKm, units)} altitude</p>
      {list.slice(0, MOST).map((t, i) => (
        <div key={i} className="pt-1">
          <p className="text-muted">{t.description || KINDS[t.kind]}</p>
          {t.downlink && <p className="font-mono">Tune to {corrected(t.downlink, at.rangeRateKmS, "down")}</p>}
          {t.uplink && <p className="font-mono">Transmit on {corrected(t.uplink, at.rangeRateKmS, "up")}</p>}
        </div>
      ))}
      {list.length > MOST && <p className="text-muted">and {list.length - MOST} more</p>}
    </div>
  )
}
