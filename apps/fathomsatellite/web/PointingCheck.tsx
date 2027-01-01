import { SettingsGroup } from "@fathom/ui"
import { useState } from "react"
import type { LatLon } from "@fathom/map/geo"
import { bodies, difference } from "./pointing.ts"
import { compass } from "./passes.ts"

const read = (text: string, low: number, high: number) => {
  const n = Number(text)
  return text.trim() !== "" && n >= low && n <= high ? n : null
}

/** The sun and the moon, to check what the antenna reads against. */
export function PointingCheck({ home, now, field }: { home: LatLon; now: number; field: string }) {
  const [azimuth, setAzimuth] = useState("")
  const [elevation, setElevation] = useState("")
  const reads = { azimuth: read(azimuth, 0, 540), elevation: read(elevation, -10, 180) }
  return (
    <SettingsGroup title="Check antenna pointing">
      <div className="flex flex-wrap gap-2 py-1">
        <label className="flex flex-col gap-1 text-xs text-muted">Rotator azimuth, °<input inputMode="decimal" className={`${field} w-20`} value={azimuth} onChange={e => setAzimuth(e.target.value)} /></label>
        <label className="flex flex-col gap-1 text-xs text-muted">Rotator elevation, °<input inputMode="decimal" className={`${field} w-20`} value={elevation} onChange={e => setElevation(e.target.value)} /></label>
      </div>
      <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1">
        {Object.entries(bodies(home, now)).map(([name, at]) => (
          <div key={name} className="contents">
            <dt className="text-muted">{name === "sun" ? "Sun" : "Moon"}</dt>
            <dd>
              <span className="font-mono">{at.azimuth.toFixed(1)}° {compass(at.azimuth)}, {at.elevation.toFixed(1)}°</span>
              {at.elevation < 0 ? ", below the horizon" : <span className="block text-xs">{difference(reads, at)}</span>}
            </dd>
          </div>
        ))}
      </dl>
      <p className="py-1 text-xs text-muted">Point the antenna at the sun by its shadow or its noise, or at the moon by eye, then type what the rotator reads. Never look at the sun. These are true directions, good to about 0.3°, without the bending of the air, which matters below 10°. Nothing here turns the antenna.</p>
    </SettingsGroup>
  )
}
