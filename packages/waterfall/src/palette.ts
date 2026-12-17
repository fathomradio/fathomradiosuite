/** Waterfall color maps. Stops run from the weakest level to the strongest. */
export type Palette = { id: string; name: string; colors: string[] }

export const PALETTES_KEY = "fathom.palettes"

export const BUILT_IN_PALETTES: Palette[] = [
  { id: "ocean", name: "Ocean", colors: ["#04080e", "#081c48", "#0c5c8c", "#28b496", "#e6be28", "#fff6d6"] },
  {
    id: "vivid",
    name: "Vivid (high contrast)",
    colors: [
      "#000000",
      "#000008",
      "#00002e",
      "#061a8c",
      "#0057ff",
      "#00c8ff",
      "#3dff9a",
      "#e8ff1a",
      "#ff9a00",
      "#ff2a00",
      "#ff0080",
      "#ffffff",
    ],
  },
  { id: "heat", name: "Heat", colors: ["#000000", "#780000", "#dc4600", "#ffc828", "#ffffec"] },
  { id: "gray", name: "Gray", colors: ["#080a0c", "#ffffff"] },
  { id: "red", name: "Night red", colors: ["#020000", "#3c0000", "#960a00", "#e63c1e", "#ffaa8c"] },
]

const HEX = /^#?([0-9a-f]{3}|[0-9a-f]{6})$/i

export function parseHex(text: string): [number, number, number] | null {
  const match = HEX.exec(text.trim())
  if (!match) return null
  let hex = match[1] ?? ""
  if (hex.length === 3) hex = hex.replace(/./g, (c) => c + c)
  return [parseInt(hex.slice(0, 2), 16), parseInt(hex.slice(2, 4), 16), parseInt(hex.slice(4, 6), 16)]
}

function slug(name: string) {
  const words = name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "")
    .slice(0, 40)
  return "user-" + (words || "palette")
}

const USER_ID = /^user-[a-z0-9-]{1,60}$/

function freeId(id: string, taken: Set<string>) {
  if (!taken.has(id)) return id
  for (let n = 2; ; n += 1) if (!taken.has(`${id}-${n}`)) return `${id}-${n}`
}

/** Read a palette file. Good palettes are kept. `error` names the first one left out. */
export function parsePalettes(
  text: string,
  fallbackName = "My palette",
): { palettes: Palette[]; error?: string; skipped: number } {
  let raw: unknown
  try {
    raw = JSON.parse(text)
  } catch {
    return { palettes: [], error: "That is not valid JSON.", skipped: 0 }
  }
  const items: unknown[] =
    Array.isArray(raw) && raw.every((item) => typeof item === "string")
      ? [{ name: fallbackName, colors: raw }]
      : Array.isArray(raw)
        ? raw
        : [raw]
  const palettes: Palette[] = []
  const taken = new Set<string>()
  let error: string | undefined
  let skipped = 0
  for (const [index, item] of items.entries()) {
    const problem = paletteProblem(item)
    if (problem) {
      error ??= items.length > 1 ? `Palette ${index + 1} left out: ${problem}` : problem
      skipped += 1
      continue
    }
    const { id, name, colors } = item as { id?: unknown; name?: unknown; colors: string[] }
    const label =
      typeof name === "string" && name.trim()
        ? name.trim().slice(0, 60)
        : items.length > 1
          ? `${fallbackName} ${index + 1}`
          : fallbackName
    const wanted = typeof id === "string" && USER_ID.test(id) ? id : slug(label)
    const unique = freeId(wanted, taken)
    taken.add(unique)
    palettes.push({ id: unique, name: label, colors: colors.map((color) => normalHex(color)) })
  }
  return error ? { palettes, error, skipped } : { palettes, skipped }
}

function paletteProblem(item: unknown): string | null {
  if (!item || typeof item !== "object") return "Each palette needs a list of colors."
  const { colors } = item as { colors?: unknown }
  if (!Array.isArray(colors) || colors.length < 2) return "A palette needs at least two colors."
  if (colors.length > 256) return "A palette can have at most 256 colors."
  const bad = colors.find((color) => typeof color !== "string" || !parseHex(color))
  if (bad !== undefined) return `Not a hex color: ${String(bad)}`
  return null
}

function normalHex(color: string) {
  const rgb = parseHex(color) ?? [0, 0, 0]
  return "#" + rgb.map((v) => v.toString(16).padStart(2, "0")).join("")
}

export function findPalette(id: string, user: Palette[]): Palette {
  return (
    user.find((palette) => palette.id === id) ??
    BUILT_IN_PALETTES.find((palette) => palette.id === id) ??
    BUILT_IN_PALETTES[0]!
  )
}

/** 256 colors from weakest to strongest, each `[r, g, b]`. */
export function paletteRamp(colors: string[]): Uint8Array {
  const stops = colors.map((color) => parseHex(color) ?? [0, 0, 0])
  const out = new Uint8Array(256 * 3)
  const last = stops.length - 1
  for (let i = 0; i < 256; i += 1) {
    const x = (i / 255) * last
    const k = Math.min(last - 1, Math.floor(x))
    const f = x - k
    const a = stops[Math.max(0, k)] ?? [0, 0, 0]
    const b = stops[Math.min(last, k + 1)] ?? a
    for (let c = 0; c < 3; c += 1) out[i * 3 + c] = Math.round((a[c] ?? 0) + ((b[c] ?? 0) - (a[c] ?? 0)) * f)
  }
  return out
}

/** The ramp as packed RGBA words, little-endian, opaque. */
export function paletteWords(colors: string[]): Uint32Array {
  const ramp = paletteRamp(colors)
  const out = new Uint32Array(256)
  for (let i = 0; i < 256; i += 1) {
    out[i] = (255 << 24) | ((ramp[i * 3 + 2] ?? 0) << 16) | ((ramp[i * 3 + 1] ?? 0) << 8) | (ramp[i * 3] ?? 0)
  }
  return out
}

export function paletteGradient(colors: string[]) {
  return `linear-gradient(to right, ${colors.join(", ")})`
}
