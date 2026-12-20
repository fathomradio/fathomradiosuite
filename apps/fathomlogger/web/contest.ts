// The contest the entry line is logging into, kept by the page between runs.
// The logbook scores it; this file only stores the setup and words the readouts.

import type { BandChangeLimit, ContestCheck, ContestDefinition, ContestRates, ContestSetup, ContestView, Multiplier } from "./api.ts"

export const CONTEST_KEY = "fathomlogger.contest"

export const MULTIPLIERS: readonly (readonly [Multiplier, string])[] = [
  ["none", "None"],
  ["dxcc", "DXCC entity"],
  ["state", "US state"],
  ["grid", "Grid square"],
  ["county", "County"],
  ["exchange", "Each exchange"],
]

const MULTIPLIER_WORDS: Record<Multiplier, string> = {
  none: "none",
  dxcc: "DXCC",
  state: "state",
  grid: "grid",
  county: "county",
  exchange: "exchange",
}

/** Whether the setup's score multiplies the points. */
export function multiplied(setup: ContestSetup): boolean {
  return setup.definition ? setup.definition.multipliers.length > 0 : setup.multiplier !== "none"
}

/** `Example QSO party · CW 2, DG 2, else 1 pt · county per band · dupe per band · rover`. */
export function definitionNote(d: ContestDefinition): string {
  const groups = Object.entries(d.points).map(([g, p]) => `${g} ${p}`)
  const points = groups.length ? `${groups.join(", ")}, else ${d.pointsPerQso} pt` : `${d.pointsPerQso} pt`
  const mults = d.multipliers.length
    ? d.multipliers.map((m) => (m.per === "contest" ? MULTIPLIER_WORDS[m.kind] : `${MULTIPLIER_WORDS[m.kind]} per ${m.per}`)).join(" + ")
    : "no multiplier"
  const dupe = d.dupe === "band-mode" ? "dupe per band and mode" : d.dupe === "band" ? "dupe per band" : "one contact per station"
  return [d.name ?? d.id, points, mults, dupe, d.rover ? "rover" : null].filter(Boolean).join(" · ")
}

/** The limits that bind an entry in `category`, worded: `10 min on a band before changing · 8 band changes an hour`. */
export function bandLimitNote(d: ContestDefinition, category: string | null | undefined): string | null {
  const binds = (l: BandChangeLimit) => !l.categories.length || (!!category && l.categories.some((c) => c.trim().toUpperCase() === category.trim().toUpperCase()))
  const words = (d.bandChanges ?? [])
    .filter(binds)
    .flatMap((l) => [
      l.minutesOnBand ? `${l.minutesOnBand} min on a band before changing` : null,
      l.perHour ? `${l.perHour} band change${l.perHour === 1 ? "" : "s"} an hour` : null,
    ])
    .filter(Boolean)
  return words.length ? words.join(" · ") : null
}

function looksLikeDefinition(d: unknown): d is ContestDefinition {
  const x = d as Partial<ContestDefinition> | null
  return !!x && typeof x.id === "string" && typeof x.pointsPerQso === "number" && Array.isArray(x.multipliers) && typeof x.points === "object"
}

type Store = Pick<Storage, "getItem" | "setItem" | "removeItem">

/** The saved setup, or null when no contest is running or the saved text is unreadable. */
export function readContest(store: Store): ContestSetup | null {
  try {
    const saved = JSON.parse(store.getItem(CONTEST_KEY) ?? "null") as Partial<ContestSetup> | null
    if (!saved || typeof saved.id !== "string" || !saved.id.trim()) return null
    const multiplier = MULTIPLIERS.some(([m]) => m === saved.multiplier) ? saved.multiplier! : "none"
    const points = Number.isInteger(saved.points) && saved.points! >= 0 ? saved.points! : 1
    const offMinutes = Number.isInteger(saved.offMinutes) && saved.offMinutes! > 0 ? saved.offMinutes! : null
    const definition = looksLikeDefinition(saved.definition) ? { ...saved.definition, bandChanges: saved.definition.bandChanges ?? [] } : null
    const category = typeof saved.category === "string" ? saved.category : null
    return { id: saved.id, points, multiplier, since: typeof saved.since === "string" ? saved.since : null, offMinutes, definition, category }
  } catch {
    return null
  }
}

/** Save `setup`, or forget the contest with null. */
export function saveContest(store: Store, setup: ContestSetup | null): void {
  if (setup) store.setItem(CONTEST_KEY, JSON.stringify(setup))
  else store.removeItem(CONTEST_KEY)
}

/**
 * The setup the form describes, or the reason it cannot start. The id is
 * the ADIF `CONTEST_ID`, upper case; points are whole and not negative.
 */
export function setupFrom(form: {
  id: string
  points: string
  multiplier: Multiplier
  since: string
  offMinutes?: string
  definition?: ContestDefinition | null
}): ContestSetup | string {
  const id = form.id.trim().toUpperCase()
  if (!id) return "Name the contest, such as ARRL-SS-CW"
  if (/\s/.test(id)) return "Use a contest id without spaces, such as ARRL-SS-CW"
  const points = Number(form.points.trim())
  if (!form.points.trim() || !Number.isInteger(points) || points < 0) return `Points per contact must be a whole number, not ${form.points}`
  const since = form.since.trim()
  if (since && !/^\d{4}-?\d{2}-?\d{2}$/.test(since)) return `${since} is not a date (YYYY-MM-DD)`
  const off = (form.offMinutes ?? "").trim()
  const offMinutes = off ? Number(off) : null
  if (offMinutes !== null && !(Number.isInteger(offMinutes) && offMinutes > 0))
    return `The shortest off period must be whole minutes, not ${off}`
  return { id, points, multiplier: form.multiplier, since: since || null, offMinutes, definition: form.definition ?? null }
}

/** `TEST-SPRINT · 12 contacts · 24 pts × 8 = 192`. */
export function scoreLine(id: string, v: Omit<ContestView, "rates">, multiplies: boolean): string {
  const contacts = `${v.qsos} contact${v.qsos === 1 ? "" : "s"}`
  const dupes = v.dupes ? ` (+${v.dupes} dupe${v.dupes === 1 ? "" : "s"})` : ""
  const score = !multiplies ? `${v.total} pts` : `${v.points} pts × ${v.multipliers} = ${v.total}`
  return `${id} · ${contacts}${dupes} · ${score}`
}

/** What logging the line would add, before Enter: `+2 pts, new multiplier`. */
export function checkNote(c: ContestCheck): string {
  const note = `+${c.points} pt${c.points === 1 ? "" : "s"}${c.newMultiplier ? ", new multiplier" : ""}`
  return c.bandChange ? `${note} · ${c.bandChange}` : note
}

/** `6 in 10 min · 14 in 60 min · on 1h05 · 2 breaks · 3 band changes`. */
export function rateLine(r: ContestRates): string {
  const on =
    r.onMinutes === null
      ? null
      : `on ${Math.floor(r.onMinutes / 60)}h${String(r.onMinutes % 60).padStart(2, "0")}, ${r.offPeriods} break${r.offPeriods === 1 ? "" : "s"}`
  const bands = `${r.bandChanges} band change${r.bandChanges === 1 ? "" : "s"}`
  return [`${r.last10} in 10 min`, `${r.last60} in 60 min`, on, bands].filter(Boolean).join(" · ")
}

/**
 * The same readouts the logbook gives, for the preview: contacts by start
 * minute, breaks of at least `offMinutes` left out of on time.
 */
export function ratesOf(rows: { date: string; time: string; band: string }[], now: Date, offMinutes: number | null): ContestRates {
  const minute = (r: { date: string; time: string }) => Date.parse(`${r.date}T${r.time.slice(0, 2)}:${r.time.slice(2, 4)}:00Z`) / 60_000
  const order = [...rows].sort((a, b) => minute(a) - minute(b))
  const t = Math.floor(now.getTime() / 60_000)
  const within = (m: number) => order.filter((r) => minute(r) <= t && t - minute(r) < m).length
  const byHour: ContestRates["byHour"] = []
  let on = 0
  let offPeriods = 0
  let bandChanges = 0
  order.forEach((r, i) => {
    const hour = `${r.date} ${r.time.slice(0, 2)}`
    const last = byHour[byHour.length - 1]
    if (last?.hour === hour) last.qsos++
    else byHour.push({ hour, qsos: 1 })
    if (i === 0) return
    const gap = minute(r) - minute(order[i - 1])
    if (offMinutes !== null && gap >= offMinutes) offPeriods++
    else on += gap
    if (r.band && order[i - 1].band && r.band !== order[i - 1].band) bandChanges++
  })
  return {
    last10: within(10),
    last60: within(60),
    byHour,
    onMinutes: offMinutes === null ? null : on,
    offPeriods: offMinutes === null ? 0 : offPeriods,
    bandChanges,
  }
}
