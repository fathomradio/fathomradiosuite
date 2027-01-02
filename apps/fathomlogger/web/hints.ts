// What may be worth a look among the spots, each with its reason, source and
// age. A hint never tunes, drafts or logs.
import type { LatLon } from "@fathom/map/geo"
import { distanceText, type Units } from "@fathom/ui/units"

import { spotKey } from "./bus.ts"
import { ageText } from "./decodes.ts"
import { reach } from "./columns.ts"
import type { RosterRow } from "./rules.ts"

export const HINT_KINDS = [
  ["opening", "Bands that come to life"],
  ["nearby", "Parks and summits near you"],
  ["returning", "Stations from your log"],
] as const
export type HintKind = (typeof HINT_KINDS)[number][0]
export type Hint = { kind: HintKind; text: string; /** The spot it is about, if one. */ spot: string | null }

const MIN = 60_000
/** A band counts as open with this many stations in `NEW`, after none in `QUIET` before. */
const OPEN = 3
const NEW = 10 * MIN
const QUIET = 30 * MIN
const NEAR_KM = 100

/** What this station's own receivers heard lately, and when the radio came to each band. */
export type Track = { since: number; heard: Map<string, { band: string; at: number }>; band: string | null; came: Map<string, number> }
export const newTrack = (now: number): Track => ({ since: now, heard: new Map(), band: null, came: new Map() })

/** Take in the spots as they are now. */
export function follow(track: Track, spots: readonly RosterRow[], dialBand: string | null, now: number): Track {
  const heard = new Map([...track.heard].filter(([, h]) => now - h.at <= NEW + QUIET))
  for (const s of spots) if (s.band && s.sources.includes("suite") && now - s.heardMs <= NEW + QUIET) heard.set(`${s.call} ${s.band} ${s.heardMs}`, { band: s.band, at: s.heardMs })
  const came = new Map(track.came)
  if (dialBand && dialBand !== track.band) came.set(dialBand, now)
  return { since: track.since, heard, band: dialBand, came }
}

function openings(track: Track, now: number): Hint[] {
  // Without half an hour of listening, silence before says nothing.
  if (now - track.since < NEW + QUIET) return []
  const lately = new Map<string, Set<string>>()
  const before = new Set<string>()
  for (const [key, { band, at }] of track.heard) {
    if (now - at > NEW) before.add(band)
    else lately.set(band, (lately.get(band) ?? new Set()).add(key.split(" ")[0]))
  }
  return [...lately].flatMap(([band, calls]) => {
    const came = track.came.get(band)
    // A band the radio has only just come to was not listened to before.
    if (calls.size < OPEN || before.has(band) || (came !== undefined && now - came < NEW + QUIET)) return []
    return [{ kind: "opening" as const, spot: null, text: `${band.toUpperCase()} may be opening: your receiver heard ${calls.size} stations in the last 10 minutes, and none in the 30 before` }]
  })
}

/** The hints for now, newest spots first, without the muted kinds. */
export function hintsFor(rows: readonly RosterRow[], track: Track, home: LatLon | null, muted: readonly HintKind[], now: number, units: Units = "metric"): Hint[] {
  const said = (s: RosterRow) => `${s.sources.join(" and ")}, ${ageText(s.heardMs, now)} ago`
  const newest = [...rows].filter((s) => !s.dupe && !s.mine).sort((a, b) => b.heardMs - a.heardMs)
  const nearby = newest.flatMap((s): Hint[] => {
    const at = s.activations.find((a) => a.reference)
    const km = at && reach(s, home)?.km
    return at && km !== undefined && km !== null && km <= NEAR_KM ? [{ kind: "nearby", spot: spotKey(s), text: `${s.call} is at ${at.reference}, ${distanceText(km, units)} from you (${said(s)})` }] : []
  })
  const returning = newest
    .filter((s) => s.known && s.sources.includes("suite"))
    .map((s): Hint => ({ kind: "returning", spot: spotKey(s), text: `${s.call} is in your log, and your receiver hears it on ${s.band?.toUpperCase() ?? s.mhz} ${s.mode} (${said(s)})` }))
  return [...openings(track, now), ...nearby.slice(0, 5), ...returning.slice(0, 5)].filter((h) => !muted.includes(h.kind))
}

const KEY = "fathomlogger.hints.muted"
type Store = Pick<Storage, "getItem" | "setItem">
export function readMuted(store: Store): HintKind[] {
  const kinds = HINT_KINDS.map(([k]) => k)
  return (store.getItem(KEY) ?? "").split(",").filter((k): k is HintKind => (kinds as string[]).includes(k))
}
export const saveMuted = (store: Store, muted: readonly HintKind[]) => store.setItem(KEY, muted.join(","))
