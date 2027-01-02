// The map and the spot list on a TV or another screen. The logbook serves the
// page; this keeps the settings and makes what it shows.

import { placeGrid } from "./activations.ts"
import type { ScreenLine, ScreensView } from "./api.ts"
import type { RosterRow } from "./rules.ts"

const SCREENS_KEY = "fathomlogger.screens"
/** Seconds between looks at the screens while they are on. */
export const SCREENS_EVERY = 2
/** Seconds between pictures of the map, at most. The page says so when none came for much longer. */
export const PICTURE_EVERY = 10
/** The most spots handed over. */
const MOST = 60

export type ScreensSetup = {
  on: boolean
  /** Where the page is opened. Empty until chosen. */
  address: string
  /** A kept view of the map, counted from 0, or null for the whole map. */
  view: number | null
}

export function readScreens(store: Pick<Storage, "getItem">): ScreensSetup {
  let saved: Partial<ScreensSetup> | null = null
  try {
    saved = JSON.parse(store.getItem(SCREENS_KEY) ?? "null")
  } catch {
    // Off, below.
  }
  const view = saved?.view
  return {
    on: saved?.on === true,
    address: typeof saved?.address === "string" ? saved.address : "",
    view: typeof view === "number" && Number.isInteger(view) && view >= 0 && view < 6 ? view : null,
  }
}

export const saveScreens = (store: Pick<Storage, "setItem">, setup: ScreensSetup) => store.setItem(SCREENS_KEY, JSON.stringify(setup))

/** What the station's page may do with the log. */
export const PAGE_LOGS = { nothing: "Not shown", log: "Log", write: "Log, and new contacts" } as const

export const SHOWS = { both: "Map and spots", map: "Map", spots: "Spots", log: "Log", write: "Log, and new contacts", nothing: "Nothing" } as const

/** A screen that is on shows the map. */
export const wantsMap = (view: ScreensView | null) => !!view?.screens.some((s) => s.here && (s.show === "both" || s.show === "map"))

export function screensLine(view: ScreensView | null): string {
  if (!view) return "Off"
  if (view.problem) return view.problem
  const here = view.screens.filter((s) => s.here).length
  return here === 0 ? "On, no screen is watching" : here === 1 ? "On, 1 screen is watching" : `On, ${here} screens are watching`
}

/** The spots in the order of the list, as the text a screen shows. */
export function screenLines(spots: RosterRow[], markOf: (spot: RosterRow) => string | null): ScreenLine[] {
  return spots.slice(0, MOST).map((s) => ({
    call: s.call,
    mhz: s.mhz,
    mode: s.mode,
    place: s.activations.map((a) => a.reference ?? a.program).join(", ") || s.entity || s.grid || placeGrid(s) || "",
    why: [...new Set([s.dupe ? "Worked before" : null, markOf(s), s.heardMe ? "Heard you" : null, ...s.watched, ...s.needs])].filter(Boolean).join(", "),
    heardMs: Math.round(s.heardMs),
  }))
}

/** The colors of the page on the screen, whatever the theme of this window. */
const COLORS: Record<string, string> = {
  abyss: "#0b1016",
  panel: "#131b24",
  line: "#2c3b4a",
  ink: "#e8edf2",
  muted: "#9fb0c0",
  amber: "#f0b429",
  foam: "#7dffe1",
  wash: "#1a2430",
}

/** The map's `<svg>` as a picture that needs nothing around it: no style sheet, no script, no link. */
export function standAlone(svg: string): string {
  return svg
    .replace(/var\(--color-([a-z]+)[^)]*\)/g, (_, name: string) => COLORS[name] ?? COLORS.ink!)
    .replace(/^<svg\b[^>]*>/, (tag) => {
      const box = /\bviewBox="[^"]*"/.exec(tag)?.[0] ?? ""
      return `<svg xmlns="http://www.w3.org/2000/svg" ${box} color="${COLORS.foam}" font-family="sans-serif">`
    })
}
