/**
 * The counties and parishes of the United States as awards count them: those
 * of 49 states with the eight of Connecticut, and Carson City. Alaska, the
 * other independent cities and the territories have none here. Bundled and
 * public domain, so nothing is fetched. The outlines are good to a few
 * kilometres.
 *
 * This is large, about 330 kB. Import it only when counties are shown, and
 * not from the entry of an app.
 */

import { COUNTIES, COUNTIES_ARCS } from "./counties-data.ts"
import { unpack, type Region } from "./places.ts"

export const COUNTIES_ATTRIBUTION = "Counties: US Census Bureau, 2021 (public domain)"

/**
 * One spelling of a county, such as `NM,DONAANA` for `NM, Doña Ana`. Logs
 * differ in spaces, points, accents and `Saint`. Empty when no state is named.
 */
export function countyKey(text: string): string {
  const [, state, name] = /^\s*([a-z]{2})\s*,(.+)$/i.exec(text) ?? []
  const form = (name ?? "").normalize("NFD").replace(/[^a-z0-9]/gi, "").toUpperCase().replace(/^SAINT/, "ST")
  return form && `${state.toUpperCase()},${form}`
}

let known: readonly Region[] | undefined

/** Every county, decoded once and shared. Its code is that of `countyKey`, its name like `Hartford, CT`. */
export const counties = (): readonly Region[] =>
  (known ??= unpack(
    COUNTIES_ARCS,
    Object.entries(COUNTIES).flatMap(([state, all]) =>
      all.split("|").map((one) => {
        const [name, rings] = one.split(":")
        return [countyKey(`${state},${name}`), `${name}, ${state}`, rings] as const
      }),
    ),
  ).regions)
