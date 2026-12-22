// Parks and summits in the spot list.

export type Activation = {
  program: "POTA" | "SOTA"
  /** Null when the spot named only the program. */
  reference: string | null
  /** From the operator's own park or summit list. */
  name: string | null
  status: "new" | "before" | "elsewhere" | "today" | "unknown"
}

/** What the log says about it. A new one is already marked under Needed. */
export function activationNote(a: Activation): string {
  switch (a.status) {
    case "unknown": return "no reference given"
    case "new": return ""
    case "before": return "worked before today"
    case "elsewhere": return "worked today, counts again here"
    case "today": return "worked today"
  }
}

/** Two activators can work each other: this station is at a park or summit too. */
export function bothActive(activations: Activation[], myRef: string): string | null {
  const mine = myRef.trim()
  if (!mine) return null
  const program = mine.includes("/") ? "SOTA" : "POTA"
  if (!activations.some((a) => a.program === program)) return null
  return program === "SOTA" ? "summit to summit" : "park to park"
}

/** The reference a draft starts with. An entry holds parks or one summit, not both. */
export function draftRef(activations: Activation[]): string {
  const known = (program: string) => activations.flatMap((a) => (a.program === program && a.reference ? [a.reference] : []))
  const parks = known("POTA")
  return parks.length ? parks.join(",") : known("SOTA")[0] ?? ""
}

export const SHOW = { all: "All spots", needed: "Needed or watched", activations: "Parks and summits" } as const
export type Show = keyof typeof SHOW

export function shows(show: Show, spot: { needs: string[]; watched: string[]; activations: Activation[] }): boolean {
  if (show === "needed") return spot.needs.length > 0 || spot.watched.length > 0
  return show === "all" || spot.activations.length > 0
}
