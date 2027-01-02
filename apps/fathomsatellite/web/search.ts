import { parseLocator } from "@fathom/map"
import { type Partner, type Plan, type Shared } from "./partners.ts"
import type { TrackPoint } from "./lines.ts"
import { passKey, type Pass, type Position } from "./passes.ts"
import type { Source, SourceReport } from "./sources.ts"
import { fallbackIds, feedName, type Kept, type Status } from "./remote.ts"
import type { Transmitter } from "./transmitters.ts"
import init, { Catalog, transmitters } from "./pkg/fathomsatellite_web.js"

export { Catalog, init }

export interface Satellite { id: number; name: string; epoch: number; source: string }
export interface Contents { satellites: Satellite[]; problems: string[]; sources: SourceReport[] }
export type Observer = [lat: number, lon: number, heightM: number, maskDeg: number]
export interface Found { passes: Pass[]; warnings: string[] }

/** The published transmitters in the downloaded files that are on. */
export function openTransmitters(status: Status | null, files: ReadonlyMap<string, Kept>): Transmitter[] {
  return (status?.feeds ?? []).filter(f => f.on && f.holds === "transmitters").flatMap(f => {
    const text = files.get(f.id)?.text
    const read = text === undefined ? {} : JSON.parse(transmitters(text)) as { transmitters?: Transmitter[] }
    return read.transmitters ?? []
  })
}

/** Every source that is on, in one catalog: the operator's own and what was downloaded. */
export function openSources(sources: readonly Source[], status: Status | null, files: ReadonlyMap<string, Kept>, known: readonly Transmitter[]): Catalog {
  const catalog = Catalog.empty()
  for (const f of status?.feeds ?? []) {
    const kept = files.get(f.id)
    if (!kept || !f.on || f.holds === "transmitters") continue
    const name = feedName(f, sources)
    if (f.holds === "fallback") catalog.addFallback(name, kept.text, kept.good, Float64Array.from(fallbackIds(known)))
    else catalog.add(name, kept.text, kept.good, false)
  }
  for (const s of sources) if (s.on) catalog.add(s.name, s.text, s.imported, s.first)
  return catalog
}

export const contents = (catalog: Catalog) => JSON.parse(catalog.contents()) as Contents

export function positionAt(catalog: Catalog, id: number, observer: Observer, utc: number): Position | null {
  const at = JSON.parse(catalog.at(id, Float64Array.from(observer), utc)) as Position | { error: string }
  return "error" in at ? null : at
}

/** How far ahead the next pass of one satellite is looked for. */
export const FAR_DAYS = 10

/** Every pass of one satellite in the ten days after `from`. */
export function passesAhead(catalog: Catalog, id: number, observer: Observer, from: number, twilight: number): Pass[] {
  const result = JSON.parse(catalog.passes(id, Float64Array.from(observer), from, from + FAR_DAYS * 86400, twilight)) as Found | { error: string }
  return "error" in result ? [] : result.passes
}

/** Where one satellite is above the ground at each of `times`. */
export function trackAt(catalog: Catalog, id: number, observer: Observer, times: readonly number[]): TrackPoint[] {
  return times.flatMap(utc => {
    const at = positionAt(catalog, id, observer, utc)
    return at ? [{ utc, lat: at.lat, lon: at.lon }] : []
  })
}

/**
 * Search the satellites one after another, a little at a time so the page
 * stays responsive. Returns a function that stops the search.
 */
export function search(
  catalog: Catalog, satellites: readonly Satellite[], observer: Observer, start: number, end: number, twilight: number,
  done: (found: Found) => void, progress: (count: number) => void,
): () => void {
  const found: Found = { passes: [], warnings: [] }
  let next = 0
  let timer = setTimeout(work)
  function work() {
    const until = performance.now() + 30
    while (next < satellites.length && performance.now() < until) {
      const s = satellites[next++]!
      const result = JSON.parse(catalog.passes(s.id, Float64Array.from(observer), start, end, twilight)) as Found | { error: string }
      if ("error" in result) found.warnings.push(`${s.name}: ${result.error}`)
      else {
        found.passes.push(...result.passes)
        found.warnings.push(...result.warnings.map(w => `${s.name}: ${w}`))
      }
    }
    if (next < satellites.length) {
      progress(next)
      timer = setTimeout(work)
    } else done(found)
  }
  return () => clearTimeout(timer)
}

/** Work out which passes are shared with which partner, a little at a time. Returns a function that stops it. */
export function planShared(
  catalog: Catalog, passes: readonly Pass[], observer: Observer, partners: readonly Partner[], minSeconds: number, done: (plan: Plan) => void,
): () => void {
  const shared = new Map<string, Shared[]>()
  const never = new Set<string>()
  const home = Float64Array.from(observer)
  const jobs = partners.flatMap(({ call, grid, heightM, minElevation }) => {
    const at = parseLocator(grid)?.center
    return at ? [{ call, at: Float64Array.from([at.lat, at.lon, heightM, minElevation]) }] : []
  }).flatMap(partner => passes.map(pass => ({ pass, ...partner })))
  let next = 0
  let timer = setTimeout(work)
  function work() {
    const until = performance.now() + 30
    while (next < jobs.length && performance.now() < until) {
      const { pass, call, at } = jobs[next++]!
      const result = JSON.parse(catalog.shared(pass.satellite, home, at, pass.start, pass.end, minSeconds)) as
        { possible: boolean; windows: Omit<Shared, "call">[] } | { error: string }
      if ("error" in result) continue
      if (!result.possible) never.add(`${pass.satellite}:${call}`)
      if (result.windows.length) shared.set(passKey(pass), [...shared.get(passKey(pass)) ?? [], ...result.windows.map(w => ({ call, ...w }))])
    }
    if (next < jobs.length) timer = setTimeout(work)
    else done({ shared, never })
  }
  return () => clearTimeout(timer)
}
