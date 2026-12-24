// Where the sun and the moon stand, to check what an antenna reads against.
// Nothing here turns it. No DOM here.
import { lunarLook } from "@fathom/map/moon"
import { solarPosition, type LatLon } from "@fathom/map/geo"

export interface Direction { azimuth: number; elevation: number }

const RAD = Math.PI / 180

/** True directions, without the bending of the air, which lifts both by half a degree at the horizon. */
export function bodies(home: LatLon, utc: number): { sun: Direction; moon: Direction } {
  const at = new Date(utc * 1000)
  // The sun is so far away that it stands the same for all of the Earth.
  const { lat, lon } = solarPosition(at).subsolar
  const [here, there, along] = [home.lat * RAD, lat * RAD, (lon - home.lon) * RAD]
  const up = Math.sin(here) * Math.sin(there) + Math.cos(here) * Math.cos(there) * Math.cos(along)
  const east = Math.cos(there) * Math.sin(along)
  const north = Math.cos(here) * Math.sin(there) - Math.sin(here) * Math.cos(there) * Math.cos(along)
  const { azimuth, elevation } = lunarLook(home, at)
  return { sun: { azimuth: (Math.atan2(east, north) / RAD + 360) % 360, elevation: Math.asin(Math.max(-1, Math.min(1, up))) / RAD }, moon: { azimuth, elevation } }
}

const side = (off: number, more: string, less: string) => (Math.abs(off) < 0.05 ? "" : `${Math.abs(off).toFixed(1)}° ${off > 0 ? more : less}`)

/** How far what the antenna reads is from where it points, when it points at `body`. */
export function difference(reads: { azimuth: number | null; elevation: number | null }, body: Direction): string {
  const parts: string[] = []
  if (reads.azimuth !== null) parts.push(side(((((reads.azimuth - body.azimuth + 180) % 360) + 360) % 360) - 180, "too far clockwise", "too far counterclockwise") || "right in azimuth")
  if (reads.elevation !== null) parts.push(side(reads.elevation - body.elevation, "too high", "too low") || "right in elevation")
  return parts.length ? `It reads ${parts.join(" and ")}.` : ""
}
