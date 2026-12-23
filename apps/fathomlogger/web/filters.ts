// The controls beside the log search. They only write the search words, so
// what they do can be read, typed and changed in the search box.

export type FilterKey = "call" | "grid" | "band" | "mode" | "confirmed" | "dxcc" | "state" | "county" | "park" | "summit" | "date" | "cqz" | "cont"

/**
 * Search words split at spaces, so a name has _ in their place. A space at the
 * end stays, because the operator may be about to type the next word.
 */
const word = (value: string) => value.trimStart().replace(/\s+/g, "_")

const isFor = (key: FilterKey) => (part: string) => part.toLowerCase().startsWith(`${key}:`)

/** The value `query` has for a filter, or empty. */
export function filterOf(query: string, key: FilterKey): string {
  const found = query.split(/\s+/).find(isFor(key))
  return found ? found.slice(key.length + 1).replace(/_/g, " ") : ""
}

/** `query` with one filter set, changed or, for an empty value, taken out. Other words stay. */
export function withFilter(query: string, key: FilterKey, value: string): string {
  const parts = query.split(/\s+/).filter(Boolean)
  const at = parts.findIndex(isFor(key))
  const next = word(value) ? [`${key}:${word(value)}`] : []
  const rest = parts.filter((p) => !isFor(key)(p))
  rest.splice(at < 0 ? rest.length : at, 0, ...next)
  return rest.join(" ")
}
