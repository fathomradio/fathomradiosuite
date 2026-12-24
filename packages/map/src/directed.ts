/**
 * The part of the world a directed CQ calls: a continent, the United States,
 * or a state or province. This is about whom the CQ is for. It says nothing
 * about where the station that calls is, or any other station.
 */

import type { LatLon } from "./geo.ts"
import { CONTINENTS } from "./places-data.ts"
import { countries, edgeAround, states, type Region } from "./places.ts"

export interface DirectedArea {
  name: string
  regions: readonly Region[]
  /** Its edge, without the borders inside. */
  edge: readonly LatLon[][]
}

const CONTINENT_NAMES: Record<string, string> = {
  AF: "Africa",
  AN: "Antarctica",
  AS: "Asia",
  EU: "Europe",
  NA: "North America",
  OC: "Oceania",
  SA: "South America",
}

const known = new Map<string, DirectedArea | undefined>()

/** Parts of a country that are an entity of their own, by the middle of their outline. */
const PARTS: Record<string, Record<string, (middle: LatLon) => boolean>> = {
  FR: { Corsica: ({ lat }) => lat > 40 && lat < 43, "French Guiana": ({ lat }) => lat < 20 },
  IT: { Sardinia: ({ lon }) => lon < 10 },
  GR: { Crete: ({ lat }) => lat < 36 },
  NO: { Svalbard: ({ lat }) => lat > 74 },
  GB: { "Northern Ireland": ({ lon }) => lon < -6 },
  MY: { "West Malaysia": ({ lon }) => lon < 106, "East Malaysia": ({ lon }) => lon > 106 },
}

/** What lists of DXCC entities call a country, and what the outlines do. */
const SAME: Record<string, string | readonly string[]> = {
  "Bosnia-Herzegovina": "Bosnia and Herzegovina",
  "Cote d'Ivoire": "Côte d'Ivoire",
  "Czechia": "Czech Republic",
  "Dem. Rep. of the Congo": "Democratic Republic of the Congo",
  "DPR of Korea": "Dem. Rep. Korea",
  "Democratic People's Rep. of Korea": "Dem. Rep. Korea",
  "Falkland Islands": "Falkland Islands / Malvinas",
  "Fed. Rep. of Germany": "Germany",
  "Federal Republic of Germany": "Germany",
  "Kerguelen Islands": "French Southern and Antarctic Lands",
  "Kingdom of Eswatini": "Kingdom of eSwatini",
  "Eswatini": "Kingdom of eSwatini",
  "Laos": "Lao PDR",
  "Republic of Kosovo": "Kosovo",
  "Republic of South Sudan": "South Sudan",
  "Republic of Turkiye": "Turkey",
  "Asiatic Turkey": "Turkey",
  "Slovak Republic": "Slovakia",
  "Somalia": ["Somalia", "Somaliland"],
  "Cyprus": ["Cyprus", "Northern Cyprus"],
  "Timor - Leste": "Timor-Leste",
  "Trinidad & Tobago": "Trinidad and Tobago",
  "Viet Nam": "Vietnam",
  "Brunei": "Brunei Darussalam",
}
const knownLand = new Map<string, readonly Region[]>()
const middle = (ring: LatLon[]): LatLon => ({
  lat: ring.reduce((sum, p) => sum + p.lat, 0) / ring.length,
  lon: ring.reduce((sum, p) => sum + p.lon, 0) / ring.length,
})

const nearest = (ring: LatLon[], to: LatLon) => {
  const far = (p: LatLon) => Math.hypot(p.lat - to.lat, p.lon - to.lon)
  return ring.reduce((best, p, i) => (far(p) < far(ring[best]!) ? i : best), 0)
}

/** Russia in two, by a straight line near the Urals from the Kara Sea to Kazakhstan. */
function russia(): { europe: Region; asia: Region } {
  const whole = countries().find((r) => r.code === "RU")!
  const europe: LatLon[][] = []
  const asia: LatLon[][] = []
  const most = Math.max(...whole.rings.map((r) => r.length))
  for (const ring of whole.rings) {
    if (ring.length === most) {
      const [a, b] = [nearest(ring, { lat: 69.2, lon: 64.9 }), nearest(ring, { lat: 52, lon: 60 })].sort((x, y) => x - y) as [number, number]
      const halves = [ring.slice(a, b + 1), [...ring.slice(b), ...ring.slice(0, a + 1)]].sort((x, y) => middle(x).lon - middle(y).lon)
      europe.push(halves[0]!)
      asia.push(halves[1]!)
    } else {
      const { lon } = middle(ring)
      ;(lon > 0 && lon < 65 ? europe : asia).push(ring)
    }
  }
  return { europe: { ...whole, name: "European Russia", rings: europe }, asia: { ...whole, name: "Asiatic Russia", rings: asia } }
}

/** Parts of a country that lie on another continent than the rest. */
const ELSEWHERE: { code: string; from: string; to: string; part: (middle: LatLon) => boolean }[] = [
  // French Guiana and Hawaii
  { code: "FR", from: "EU", to: "SA", part: ({ lat }) => lat < 20 },
  { code: "US", from: "NA", to: "OC", part: ({ lat }) => lat < 24 },
]

function continent(key: string): Region[] {
  const members = new Set(CONTINENTS[key])
  const all = countries()
  const some = (code: string, take: (ring: LatLon[]) => boolean) =>
    all.filter((r) => r.code === code).map((r) => ({ ...r, rings: r.rings.filter(take) }))
  const regions = all
    .filter((r) => r.code !== "RU" && members.has(r.code || r.name))
    .flatMap((r) => {
      const off = ELSEWHERE.find((e) => e.code === r.code && e.from === key)
      return off ? some(r.code, (ring) => !off.part(middle(ring))) : [r]
    })
  const more = ELSEWHERE.filter((e) => e.to === key).flatMap((e) => some(e.code, (ring) => e.part(middle(ring))))
  const half = key === "EU" ? [russia().europe] : key === "AS" ? [russia().asia] : []
  return [...regions, ...more, ...half]
}

/** The land of a DXCC entity, where the bundled outlines have it by itself. */
function findEntity(entity: string): readonly Region[] {
  if (/^United States( of America)?$/.test(entity)) return states().filter((r) => /^US-(?!AK|HI)/.test(r.code))
  if (entity === "Alaska" || entity === "Hawaii") return states().filter((r) => r.name === entity)
  if (entity === "European Russia") return [russia().europe]
  if (entity === "Asiatic Russia") return [russia().asia]
  for (const [code, parts] of Object.entries(PARTS)) {
    const part = Object.hasOwn(parts, entity) && parts[entity]
    if (part) return countries().filter((r) => r.code === code).map((r) => ({ ...r, name: entity, rings: r.rings.filter((ring) => part(middle(ring))) }))
  }
  // Each has two entities or more, which the outlines cannot tell apart.
  if (["Malaysia", "United Kingdom"].includes(entity)) return []
  const names = Object.hasOwn(SAME, entity) ? [SAME[entity]!].flat() : [entity]
  return countries()
    .filter((r) => names.includes(r.name))
    .map((r) => {
      const parts = Object.values(PARTS[r.code] ?? {})
      return parts.length ? { ...r, rings: r.rings.filter((ring) => !parts.some((p) => p(middle(ring)))) } : r
    })
}

/**
 * The land of a DXCC entity by its name. None for the many that the outlines
 * do not have by themselves, such as small islands, or England.
 */
export function entityLand(entity: string): readonly Region[] {
  let land = knownLand.get(entity)
  if (!land) knownLand.set(entity, (land = findEntity(entity)))
  return land
}

/**
 * The outline of a DXCC entity by its name, for a station that gave no grid.
 * Undefined for the many that are no country of their own here. Label it as
 * what the call stands for. It is not where the station is.
 */
export function entityArea(entity: string): DirectedArea | undefined {
  const regions = entityLand(entity)
  return regions.length ? { name: entity, regions, edge: edgeAround(regions) } : undefined
}

/**
 * The area for the word after CQ, such as `EU`, `USA` or `TX`. Undefined for
 * `DX`, which is no area, and for every other word, such as a prefix. The
 * continents are those of Natural Earth, whole countries at a time but for
 * Russia, French Guiana and Hawaii. A contest can draw them differently.
 */
export function directedArea(word: string): DirectedArea | undefined {
  const key = word.trim().toUpperCase()
  if (!known.has(key)) {
    const found = find(key)
    known.set(key, found && { ...found, edge: edgeAround(found.regions) })
  }
  return known.get(key)
}

function find(key: string): Omit<DirectedArea, "edge"> | undefined {
  if (key === "US" || key === "USA") return { name: "United States", regions: countries().filter((r) => r.code === "US") }
  if (Object.hasOwn(CONTINENT_NAMES, key)) {
    return { name: CONTINENT_NAMES[key], regions: continent(key) }
  }
  if (!/^[A-Z]{2}$/.test(key)) return undefined
  // Those of the United States and Canada share no letters. Australia's have three.
  const state = states().find((r) => r.code === `US-${key}` || r.code === `CA-${key}`)
  return state && { name: state.name, regions: [state] }
}

