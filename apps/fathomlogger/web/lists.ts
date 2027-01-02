// Words for the public lists: who uses which service, and parks and summits.

import type { ListKind, ListView, Member, Place, Row } from "./api.ts"

export const LISTS: Record<ListKind, { name: string; about: string }> = {
  lotw: { name: "LoTW users", about: "Calls that upload to LoTW, with the day of the last upload." },
  eqsl: { name: "eQSL members", about: "Calls whose eQSL cards count for awards (Authenticity Guaranteed)." },
  clublog: { name: "Club Log users", about: "Calls that upload to Club Log, and who takes card requests there (OQRS)." },
  parks: { name: "Parks", about: "Parks on the Air, with the grid of each park." },
  summits: { name: "Summits", about: "Summits on the Air, with height, points, region and position." },
  us: { name: "US calls", about: "Every US license from the FCC: name, town, state, ZIP code and class. A download of about 190 MB." },
  canada: { name: "Canadian calls", about: "Every Canadian call sign from the government: name, town and province." },
  hunted: { name: "Parks you hunted", about: "Your own file from the Parks on the Air site: sign in there, open My Stats, and press Export CSV beside Hunted Parks. These parks are no longer marked as new. Your log does not change." },
  zips: { name: "US counties", about: "The counties each ZIP code is in, from the Census Bureau. With US calls it gives the home county, or the few it could be." },
}

/** The site gives this one only to its owner. */
export const onlyFromFile = (kind: ListKind): boolean => kind === "hunted"

const DAY_MS = 86_400_000

export function listNote(l: ListView, now: number): string {
  if (l.busy) return "Downloading…"
  if (!l.rows) return onlyFromFile(l.kind) ? "Not read yet" : "Not fetched"
  const days = Math.floor((now - l.fetchedMs) / DAY_MS)
  return `${l.rows.toLocaleString("en-US")} entries, ${days < 1 ? "from today" : days === 1 ? "1 day old" : `${days} days old`}`
}

/** Days since a day such as `2026-12-01`. */
export const daysSince = (day: string, now: number): number => Math.max(0, Math.floor((now - Date.parse(`${day}T00:00:00Z`)) / DAY_MS))

/** `LoTW, last upload 2026-12-01 · eQSL · card requests at Club Log`, or empty. */
export function memberText(m: Member | undefined): string {
  if (!m) return ""
  return [m.lotw && `LoTW, last upload ${m.lotw}`, m.eqsl && "eQSL", m.clublog && `Club Log, last upload ${m.clublog}`, m.oqrs && "takes card requests at Club Log"].filter(Boolean).join(" · ")
}

/** `Example Peak · 500 m · 4 points, 3 more in season · Example Hills · FN31SM`. */
export function placeText(p: Place): string {
  const points = p.points === null ? "" : `${p.points} ${p.points === 1 ? "point" : "points"}${p.bonus ? `, ${p.bonus} more in season` : ""}`
  const times = p.activations === null ? "" : p.activations === 0 ? "never activated" : `activated ${p.activations} ${p.activations === 1 ? "time" : "times"}`
  return [p.name, p.altM !== null && `${p.altM} m`, points, p.area, times, p.grid, p.hunted !== null && `the park site credits you with ${p.hunted} ${p.hunted === 1 ? "contact" : "contacts"}`, p.closed && "does not count today"].filter(Boolean).join(" · ")
}

/** What the log has of a park or summit, newest contact first. */
export function placeHistory(rows: Pick<Row, "date" | "call">[], today: string): string {
  if (!rows.length) return "never worked"
  const now = rows.filter((r) => r.date === today).length
  const times = `worked ${rows.length} ${rows.length === 1 ? "time" : "times"}`
  return now ? `${times}, today with ${[...new Set(rows.filter((r) => r.date === today).map((r) => r.call))].join(", ")}` : `${times}, last on ${rows[0]!.date}`
}
