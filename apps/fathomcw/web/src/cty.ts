// Country lookup from a cty.dat file (the standard country file format that
// contest loggers read). The operator loads the file; Fathom never downloads it.
//
// Format: an entity line
//   Name:  CQ:  ITU:  Cont:  Lat:  Lon:  GMT:  Prefix:
// followed by its prefixes and exact calls (`=CALL`), comma separated, up to
// a `;`. Any entry can override the zones: `(5)` CQ, `[8]` ITU, `{NA}`
// continent, `<lat/lon>`, `~tz~`.

import { baseCall } from "./stations.ts"

export type Entity = {
  name: string
  /** Primary prefix, the entity's short name: K, DL, VP8/h. A leading * (WAE-only) is dropped. */
  prefix: string
  cq: number
  itu: number
  continent: string
}

export type CtyDat = {
  /** Prefix → entity, longest prefix wins. */
  prefixes: Map<string, Entity>
  /** Exact calls (`=CALL`). */
  calls: Map<string, Entity>
  longest: number
  entities: number
}

export function parseCty(text: string): CtyDat {
  const prefixes = new Map<string, Entity>()
  const calls = new Map<string, Entity>()
  let longest = 0
  let entities = 0
  let current: Entity | null = null
  let list = ""
  const flush = () => {
    if (!current) return
    for (const raw of list.split(",")) {
      const entry = raw.trim()
      if (!entry) continue
      const exact = entry.startsWith("=")
      const body = exact ? entry.slice(1) : entry
      const key = body.replace(/[([<{~].*$/, "").toUpperCase()
      if (!key) continue
      const cq = /\((\d+)\)/.exec(body)
      const itu = /\[(\d+)\]/.exec(body)
      const cont = /\{([A-Z]{2})\}/.exec(body)
      const entity: Entity =
        cq || itu || cont
          ? {
              ...current,
              cq: cq ? Number(cq[1]) : current.cq,
              itu: itu ? Number(itu[1]) : current.itu,
              continent: cont ? cont[1] : current.continent,
            }
          : current
      if (exact) calls.set(key, entity)
      else {
        prefixes.set(key, entity)
        longest = Math.max(longest, key.length)
      }
    }
    list = ""
  }
  for (const line of text.split(/\r?\n/)) {
    if (!line.trim()) continue
    if (!/^\s/.test(line) && line.includes(":")) {
      flush()
      const fields = line.split(":").map((field) => field.trim())
      if (fields.length < 8) {
        current = null
        continue
      }
      current = {
        name: fields[0],
        prefix: fields[7].replace(/^\*/, ""),
        cq: Number(fields[1]) || 0,
        itu: Number(fields[2]) || 0,
        continent: fields[3],
      }
      entities += 1
      continue
    }
    if (!current) continue
    const end = line.indexOf(";")
    list += `${end >= 0 ? line.slice(0, end) : line},`
    if (end >= 0) {
      flush()
      current = null
    }
  }
  flush()
  return { prefixes, calls, longest, entities }
}

const IGNORED_SUFFIX = new Set(["P", "M", "QRP", "A", "B", "LH", "J"])

/** The part of a call that decides its country: `DL` in DL/K1AMXT, `KH6` in K1AMXT/KH6. */
export function countryPart(call: string): string | null {
  const upper = call.trim().toUpperCase()
  const parts = upper.split("/").filter(Boolean)
  if (parts.includes("MM") || parts.includes("AM")) return null
  if (parts.length === 1) return upper
  const home = baseCall(upper)
  const others = parts.filter((part) => part !== home && !IGNORED_SUFFIX.has(part) && !/^\d$/.test(part))
  if (others.length) return others.sort((a, b) => a.length - b.length)[0]
  // K1AMXT/4 or K1AMXT/P: still the home country.
  return home
}

export function lookupEntity(cty: CtyDat, call: string): Entity | null {
  const upper = call.trim().toUpperCase()
  const whole = cty.calls.get(upper)
  if (whole) return whole
  const part = countryPart(upper)
  if (part === null) return null
  // K1AMXT/4 and K1AMXT/P keep the home call's exact entry; DL/K1AMXT does not.
  const home = cty.calls.get(baseCall(upper))
  if (home && part === baseCall(upper)) return home
  for (let n = Math.min(part.length, cty.longest); n > 0; n -= 1) {
    const hit = cty.prefixes.get(part.slice(0, n))
    if (hit) return hit
  }
  return null
}

/**
 * The CQ WPX prefix: the letters and digits up to the last digit of the
 * prefix. K1AMXT → K1, KH6AABCD → KH6, K1AMXT/4 → K4, DL/K1AMXT → DL0, 3DA0XYZ → 3DA0.
 */
export function wpxPrefix(call: string): string | null {
  const upper = call.trim().toUpperCase()
  const parts = upper.split("/").filter(Boolean)
  if (!parts.length) return null
  const home = baseCall(upper)
  const homePrefix = (/^(.*\d)[A-Z]+$/.exec(home)?.[1] ?? "").replace(/^$/, home)
  const digitSuffix = parts.find((part) => part !== home && /^\d$/.test(part))
  if (digitSuffix) return homePrefix.replace(/\d+$/, digitSuffix)
  const other = parts.find((part) => part !== home && !IGNORED_SUFFIX.has(part) && part !== "MM" && part !== "AM")
  if (other) return /\d$/.test(other) ? other : `${other}0`
  return homePrefix
}
