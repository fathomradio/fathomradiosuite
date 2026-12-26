// The stations the logger lists, on a waterfall. Every app of the suite takes
// the colors, the words and the places of the labels from here.

export type BandMarker = {
  call: string
  freq_hz: number
  mode?: string
  heard_ms: number
  sources: string[]
  standing?: string
  note?: string
}

/** After this long without a list the markers are cleared. */
export const MARKERS_OVER_MS = 15_000

/** The list from the station, without what cannot be drawn. */
export function readMarkers(value: unknown): BandMarker[] {
  const list = (value as { markers?: unknown } | null)?.markers
  if (!Array.isArray(list)) return []
  return list.filter((m): m is BandMarker =>
    typeof m?.call === "string" && m.call !== "" && Number.isFinite(m.freq_hz) && m.freq_hz > 0 && Number.isFinite(m.heard_ms) && Array.isArray(m.sources) && m.sources.every((s: unknown) => typeof s === "string"))
}

/** Heard by an app of this station, reported by others, or both. */
export type Origin = "here" | "outside" | "both"
export function originOf(m: Pick<BandMarker, "sources">): Origin {
  const here = m.sources.includes("suite")
  return !here ? "outside" : m.sources.length > 1 ? "both" : "here"
}

/** Colors that can be told apart on every palette, over a dark label. */
export const ORIGIN_COLOR: Record<Origin, string> = { here: "#5ee08a", both: "#5ee08a", outside: "#7cc4ff" }
export const ORIGIN_WORDS: Record<Origin, string> = { here: "heard here", both: "heard here and reported", outside: "reported by others" }
/** A line is not for color alone: a station that only others heard has a dashed one. */
export const originLine = (o: Origin): "solid" | "dashed" => (o === "outside" ? "dashed" : "solid")

/** What stands before the call: a star for something new, a dot for something needed. */
export const standingMark = (m: Pick<BandMarker, "standing">): string => (m.standing === "new" ? "★ " : m.standing === "needed" ? "• " : "")

const NAMES: Record<string, string> = { suite: "this station", cluster: "a cluster", rbn: "RBN", pota: "POTA", sota: "SOTA", pskreporter: "PSK Reporter" }

/** Everything about it in one line, for the tooltip and for a screen reader. */
export function markerWords(m: BandMarker, now: number): string {
  const minutes = Math.max(0, Math.round((now - m.heard_ms) / 60_000))
  return [
    `${m.call} ${(m.freq_hz / 1000).toFixed(1)} kHz${m.mode ? ` ${m.mode}` : ""}`,
    m.standing === "dupe" ? "worked before" : "",
    m.note ?? "",
    `${ORIGIN_WORDS[originOf(m)]}: ${m.sources.map((s) => NAMES[s] ?? s).join(", ")}`,
    minutes < 1 ? "just now" : `${minutes} min ago`,
  ].filter(Boolean).join(" · ")
}

/** The park or summit in its note, such as `US-9998` or `W1/AA-001`. */
export const referenceOf = (m: Pick<BandMarker, "note">): string => /(?<![\w/-])(?:[A-Z0-9]{1,4}-\d{4,5}|[A-Z0-9]{1,4}\/[A-Z]{2}-\d{3})(?![\w-])/.exec(m.note ?? "")?.[0] ?? ""

/** What the label says: what it is worth, the call, and its park or summit. */
export const labelText = (m: BandMarker): string => [standingMark(m) + m.call, referenceOf(m)].filter(Boolean).join(" ")

export type Placed = { marker: BandMarker; /** 0 to 1 from the left. */ left: number; /** 0 is the row nearest the top. */ row: number }

const rank = (m: BandMarker) => (m.standing === "new" ? 0 : m.standing === "needed" ? 1 : m.standing === "dupe" ? 3 : 2)

/**
 * The markers in view, each in the first row where its label has room. The
 * ones that matter most are placed first, and `hidden` counts those without
 * room. `at` gives the place of a frequency from 0 to 1, or null out of view.
 */
export function placeMarkers(markers: BandMarker[], at: (hz: number) => number | null, widthPx: number, rows = 3, labelPx = (m: BandMarker) => labelText(m).length * 7 + 14): { placed: Placed[]; hidden: number } {
  const taken: [number, number][][] = Array.from({ length: rows }, () => [])
  const placed: Placed[] = []
  let hidden = 0
  const seen = markers.flatMap((marker) => {
    const left = at(marker.freq_hz)
    return left === null || !(left >= 0 && left <= 1) ? [] : [{ marker, left }]
  })
  for (const { marker, left } of seen.sort((a, b) => rank(a.marker) - rank(b.marker) || b.marker.heard_ms - a.marker.heard_ms)) {
    const half = labelPx(marker) / 2
    const [from, to] = [left * widthPx - half, left * widthPx + half]
    const row = taken.findIndex((spans) => spans.every(([a, b]) => to <= a || from >= b))
    if (row < 0) hidden++
    else {
      taken[row]!.push([from, to])
      placed.push({ marker, left, row })
    }
  }
  return { placed: placed.sort((a, b) => a.left - b.left), hidden }
}
