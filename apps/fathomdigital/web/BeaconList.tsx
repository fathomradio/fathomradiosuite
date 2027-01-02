// The latest from each WSPR station on each band.

import { Button, cn } from "@fathom/ui"
import type { LatLon } from "@fathom/map/geo"
import { awayText, wattsText, type Beacon } from "./beacons.ts"
import { signed, utcTime } from "./decodes.ts"
import type { Units } from "./stations.ts"

const ROW = "grid grid-cols-[5ch_4ch_3ch_5ch_1fr_6ch_6ch] gap-x-2 px-2 font-mono text-xs leading-5"

export function BeaconList({ beacons, home, units, onClear }: { beacons: Beacon[]; home: LatLon | undefined; units: Units; onClear: () => void }) {
  return (
    <>
      <div className="flex items-center justify-between border-b border-line px-2 text-xs text-muted">
        <span>{home ? "The latest report from each station on each band, for one day" : "Enter your grid square in Settings to see distances"}</span>
        <Button size="sm" variant="ghost" className="h-6 shrink-0" disabled={!beacons.length} onClick={onClear}>Clear</Button>
      </div>
      <div aria-hidden className={cn(ROW, "border-b border-line text-muted")}>
        <span>UTC</span><span>Band</span><span className="text-right">dB</span><span className="text-right">Drift</span><span>Call</span><span>Grid</span><span className="text-right">{units === "imperial" ? "Miles" : "km"}</span>
      </div>
      <ol tabIndex={0} aria-label="Latest from each station" className="min-h-0 flex-1 overflow-y-auto py-1">
        {!beacons.length && <li className="px-2 text-sm text-muted">Stations appear here after the first period.</li>}
        {beacons.map((b) => {
          const away = awayText(home, b.grid, units)
          const about = `Heard ${b.times === 1 ? "once" : `${b.times} times`}. Reported power ${wattsText(b.dbm)}. Audio frequency ${Math.round(b.hz)} Hz, ${signed(b.dtS, 1)} s${b.trial ? ". From a recording or the test signals" : ""}`
          return (
            <li key={`${b.trial ? "trial" : ""} ${b.call} ${b.band}`} className={cn(ROW, b.trial && "text-muted")} title={about}>
              <span className="text-muted">{utcTime(b.atMs).slice(0, 5)}</span>
              <span title={b.band ? undefined : "The radio's frequency was not known"}>{b.band ?? "–"}</span>
              <span className="text-right">{Math.round(b.snrDb)}</span>
              <span className="text-right text-muted">{b.driftHz === null ? "" : signed(b.driftHz, 1)}</span>
              <span>{b.call} <span className="whitespace-nowrap text-muted">{wattsText(b.dbm)}</span></span>
              <span>{b.grid}</span>
              <span className="text-right">{away?.replace(/ (km|mi)$/, "")}</span>
            </li>
          )
        })}
      </ol>
    </>
  )
}
