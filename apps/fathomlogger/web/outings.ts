import type { Outing, OutingId } from "./api.ts"

const HOUR = 3_600_000

export const outingKey = (o: OutingId) => `${o.date} ${o.reference} ${o.call}`

/** The contacts the operator wants from each park or summit. Null shows none. */
export type OutingGoal = { park: number | null; summit: number | null }
export const GOAL_KEY = "fathomlogger.outing.goal"

const count = (n: unknown): number | null => (typeof n === "number" && Number.isInteger(n) && n > 0 && n < 100_000 ? n : null)

export function readGoal(store: Pick<Storage, "getItem">): OutingGoal {
  try {
    const kept = JSON.parse(store.getItem(GOAL_KEY) ?? "null") as Partial<OutingGoal> | null
    return { park: count(kept?.park), summit: count(kept?.summit) }
  } catch {
    return { park: null, summit: null }
  }
}

/** A typed goal: a whole number, or empty for none. */
export const typedGoal = (text: string): number | null => (/^\d+$/.test(text.trim()) ? count(Number(text)) : null)

/** The parks or the summit in a field, each once. */
export const ownRefs = (field: string): string[] => [...new Set(field.toUpperCase().split(",").map((r) => r.trim()).filter(Boolean))]

/** Today's activation at each place, by the UTC day. Null for a place with no contact yet. */
export function underway(all: Outing[], myRef: string, call: string, now: number): { reference: string; outing: Outing | null }[] {
  const today = new Date(now).toISOString().slice(0, 10)
  return ownRefs(myRef).map((reference) => ({
    reference,
    outing: all.find((o) => o.date === today && o.reference === reference && o.call === call.toUpperCase()) ?? null,
  }))
}

/** Counted contacts an hour over the last 60 minutes, or null until 10 minutes have passed. */
export function pace(o: Outing, now: number): number | null {
  const first = o.timesMs[0]
  if (first === undefined || now - first < HOUR / 6) return null
  const span = Math.min(HOUR, now - first)
  return (o.timesMs.filter((t) => t > now - span - 1 && t <= now).length * HOUR) / span
}

/** Until the UTC day ends, when the activation starts over. */
export const dayLeftMs = (now: number): number => 24 * HOUR - (now % (24 * HOUR))

const minutes = (ms: number) => {
  const m = Math.ceil(ms / 60_000)
  return m < 60 ? `${m} min` : `${Math.floor(m / 60)} h ${m % 60} min`
}

/** How the activation at one place goes. */
export function progressLine(reference: string, o: Outing | null, goal: OutingGoal, now: number): string {
  const wanted = reference.includes("/") ? goal.summit : goal.park
  const have = o?.counted ?? 0
  const parts = [`${reference}: ${wanted ? `${have} of ${wanted}` : have}${have === 1 && !wanted ? " contact" : " contacts"} today`]
  const rate = o && pace(o, now)
  if (rate !== null) parts.push(`${Math.round(rate)} an hour`)
  if (wanted && have >= wanted) parts.push("goal reached")
  else if (wanted && rate) {
    const left = ((wanted - have) / rate) * HOUR
    parts.push(left < dayLeftMs(now) ? `about ${minutes(left)} to go` : "not before the UTC day ends at this pace")
  }
  if (o?.both) parts.push(`${o.both} ${reference.includes("/") ? "summit to summit" : "park to park"}`)
  if (dayLeftMs(now) <= HOUR) parts.push(`the UTC day ends in ${minutes(dayLeftMs(now))}`)
  return parts.join(" · ")
}

export type PlaceTotal = { reference: string; name: string | null; days: number; contacts: number; last: string }

/** Every place once, the one with most days first. Two calls at a place on one day are one day. */
export function places(all: Outing[]): PlaceTotal[] {
  const by = new Map<string, PlaceTotal & { on: Set<string> }>()
  for (const o of all) {
    const p = by.get(o.reference) ?? { reference: o.reference, name: o.name, days: 0, contacts: 0, last: "", on: new Set<string>() }
    p.on.add(o.date)
    p.contacts += o.counted
    if (o.date > p.last) p.last = o.date
    by.set(o.reference, p)
  }
  return [...by.values()].map(({ on, ...p }) => ({ ...p, days: on.size })).sort((a, b) => b.days - a.days || a.reference.localeCompare(b.reference))
}

/** The best activations. The earlier one keeps a record that is only equalled. */
export function records(all: Outing[]): { what: string; value: number; outing: Outing }[] {
  const best = (what: string, value: (o: Outing) => number) => {
    let top: Outing | null = null
    for (const o of [...all].reverse()) if (value(o) > (top ? value(top) : 0)) top = o
    return top ? [{ what, value: value(top), outing: top }] : []
  }
  return [
    ...best("Most contacts", (o) => o.counted),
    ...best("Most in 60 minutes", (o) => o.bestHour),
    ...best("Most stations at a park or summit", (o) => o.both),
    ...best("Most bands", (o) => o.bands.length),
  ]
}
