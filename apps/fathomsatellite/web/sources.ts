// Where the orbital elements come from. Kept on this device only. No DOM here.

export interface Source {
  name: string
  text: string
  /** When it was opened, UTC Unix seconds. */
  imported: number
  on: boolean
  /** Its elements win over newer ones from other sources. */
  first: boolean
}

/** What the WebAssembly package says about one source. */
export interface SourceReport {
  name: string
  /** Satellites read from it, and those whose elements are used. */
  read: number
  used: number
  /** Epochs of its oldest and newest elements, or null when it has none. */
  oldest: number | null
  newest: number | null
}

export const MAX_SOURCES = 20

const source = (v: unknown): Source[] => {
  const s = (v && typeof v === "object" ? v : {}) as Partial<Record<keyof Source, unknown>>
  return typeof s.name === "string" && typeof s.text === "string"
    ? [{ name: s.name, text: s.text, imported: Number(s.imported) || 0, on: s.on !== false, first: s.first === true }] : []
}

/** Stored sources. Before there could be several, one was stored by itself. */
export function parseSources(text: string | null): Source[] {
  try {
    const v: unknown = JSON.parse(text ?? "[]")
    return (Array.isArray(v) ? v : [v]).flatMap(source).slice(0, MAX_SOURCES)
  } catch { return [] }
}

/** `sources` with `next` added, or in place of the one with its name, whose choices stay. `first` is for a new one. */
export function withSource(sources: readonly Source[], next: Pick<Source, "name" | "text" | "imported">, first = false): Source[] {
  if (sources.some(s => s.name === next.name)) return sources.map(s => s.name === next.name ? { ...s, ...next } : s)
  return [...sources, { ...next, on: true, first }]
}

/** A name for pasted elements that no source has yet. */
export function pastedName(sources: readonly Source[], wanted: string): string {
  const name = wanted.trim().slice(0, 60)
  if (name) return name
  let n = 1
  while (sources.some(s => s.name === `Pasted ${n}`)) n++
  return `Pasted ${n}`
}
