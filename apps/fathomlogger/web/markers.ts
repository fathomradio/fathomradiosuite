// What the waterfalls of the other apps mark: the stations of the spot list.
import type { BandMarker } from "./api.ts"
import { everNew } from "./alerts.ts"
import type { RosterRow } from "./rules.ts"

/** Most markers the station passes on in one list. */
export const MOST = 200

/** The station refuses a list with a longer text or a control character. */
const cut = (text: string, most: number) => [...text.replace(/\p{Cc}/gu, " ")].slice(0, most).join("").trim()

function markerOf(s: RosterRow): BandMarker {
  const places = s.activations.flatMap((a) => a.reference ?? [])
  return {
    call: cut(s.call, 20), freq_hz: s.freqHz, mode: cut(s.mode, 16), heard_ms: s.heardMs,
    sources: s.sources.slice(0, 8).map((source) => cut(source, 16)).filter(Boolean),
    standing: s.dupe ? "dupe" : s.needs.some(everNew) ? "new" : s.needs.length ? "needed" : "",
    note: cut([...s.needs, ...s.watched.map((w) => `watched: ${w}`), ...places].join(", "), 80),
  }
}

/** The stations nearest the dial, or the newest without one, in order of frequency. */
export function markersOf(rows: RosterRow[], dialHz: number | null): BandMarker[] {
  const near = rows.filter((s) => !s.mine && s.call.trim() && Number.isInteger(s.freqHz) && s.freqHz > 0)
    .sort((a, b) => (dialHz ? Math.abs(a.freqHz - dialHz) - Math.abs(b.freqHz - dialHz) : b.heardMs - a.heardMs))
  return near.slice(0, MOST).sort((a, b) => a.freqHz - b.freqHz || a.call.localeCompare(b.call)).map(markerOf)
}
