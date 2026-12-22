import type { Pass, Position } from "./passes.ts"
import init, { Catalog } from "./pkg/fathomsatellite_web.js"

export { Catalog, init }

export interface Satellite { id: number; name: string; epoch: number }
export interface Contents { satellites: Satellite[]; problems: string[] }
export type Observer = [lat: number, lon: number, heightM: number, maskDeg: number]
export interface Found { passes: Pass[]; warnings: string[] }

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
  catalog: Catalog, satellites: readonly Satellite[], observer: Observer, start: number, end: number,
  done: (found: Found) => void, progress: (count: number) => void,
): () => void {
  const found: Found = { passes: [], warnings: [] }
  let next = 0
  let timer = setTimeout(work)
  function work() {
    const until = performance.now() + 30
    while (next < satellites.length && performance.now() < until) {
      const s = satellites[next++]!
      const result = JSON.parse(catalog.passes(s.id, Float64Array.from(observer), start, end)) as Found | { error: string }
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
