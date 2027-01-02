// Which readings and charts the page shows, and in what order. No DOM here.

/** Readings of the satellite now, in the order the page starts with. */
export const ROWS = [
  ["azimuth", "Azimuth"], ["elevation", "Elevation"], ["range", "Range"], ["ground", "Ground distance"], ["altitude", "Altitude"],
  ["speed", "Speed"], ["sunlight", "Sunlight"], ["sky", "Sky at my station"], ["coverage", "Coverage"],
] as const
export type RowId = typeof ROWS[number][0]
export const rowName = (id: RowId) => ROWS.find(([r]) => r === id)![1]

export type Look = "plain" | "large" | "amber" | "foam"
export const LOOKS: readonly (readonly [Look, string])[] = [["plain", "Plain"], ["large", "Large"], ["amber", "Large, highlight color"], ["foam", "Large, second color"]]

export interface Row { id: RowId; shown: boolean; look: Look }
export const DEFAULT_ROWS: Row[] = ROWS.map(([id]) => ({ id, shown: true, look: "plain" }))

/** Stored rows. One that is missing, such as a new reading, goes to the end. */
export function parseRows(v: unknown): Row[] {
  const rows: Row[] = []
  for (const r of (Array.isArray(v) ? v : []) as (Partial<Row> | null)[]) {
    const known = DEFAULT_ROWS.find(d => d.id === r?.id)
    if (!known || rows.some(o => o.id === known.id)) continue
    rows.push({ id: known.id, shown: r!.shown !== false, look: LOOKS.find(([l]) => l === r!.look)?.[0] ?? "plain" })
  }
  return [...rows, ...DEFAULT_ROWS.filter(d => !rows.some(r => r.id === d.id))]
}

/** The rows with one moved up or down. At the edge nothing changes. */
export function moveRow(rows: readonly Row[], id: RowId, by: 1 | -1): Row[] {
  const next = [...rows]
  const at = next.findIndex(r => r.id === id)
  const to = at + by
  if (at < 0 || to < 0 || to >= next.length) return next
  ;[next[at], next[to]] = [next[to]!, next[at]!]
  return next
}

export const PANELS = [
  ["timeline", "Timeline"], ["map", "Map"], ["shadow", "Earth's shadow on the map"], ["sky", "Sky chart"], ["horizon", "Horizon chart"], ["elevation", "Elevation chart"],
] as const
export type PanelId = typeof PANELS[number][0]
export type Panels = Record<PanelId, boolean>
export const DEFAULT_PANELS: Panels = { timeline: true, map: true, shadow: false, sky: true, horizon: false, elevation: true }

export const parsePanels = (v: unknown): Panels => {
  const p = (v && typeof v === "object" ? v : {}) as Partial<Record<PanelId, unknown>>
  return Object.fromEntries(PANELS.map(([id]) => [id, typeof p[id] === "boolean" ? p[id] : DEFAULT_PANELS[id]])) as Panels
}
