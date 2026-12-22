import { parseLocator } from "@fathom/map"
import { type Partner, type Plan, type Shared } from "./partners.ts"
import { passKey, type Pass, type Position } from "./passes.ts"
import type { Source, SourceReport } from "./sources.ts"
import init, { Catalog } from "./pkg/fathomsatellite_web.js"

export { Catalog, init }

export interface Satellite { id: number; name: string; epoch: number; source: string }
export interface Contents { satellites: Satellite[]; problems: string[]; sources: SourceReport[] }
export type Observer = [lat: number, lon: number, heightM: number, maskDeg: number]
export interface Found { passes: Pass[]; warnings: string[] }

/** Every source that is on, in one catalog. */
export function openSources(sources: readonly Source[]): Catalog {
  const catalog = Catalog.empty()
  for (const s of sources) if (s.on) catalog.add(s.name, s.text, s.imported, s.first)
  return catalog
}

export const contents = (catalog: Catalog) => JSON.parse(catalog.contents()) as Contents

export function positionAt(catalog: Catalog, id: number, observer: Observer, utc: number): Position | null {
  const at = JSON.parse(catalog.at(id, Float64Array.from(observer), utc)) as Position | { error: string }
  return "error" in at ? null : at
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
