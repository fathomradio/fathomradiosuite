// The panels of this app, for the workspace that the Fathom apps share, and
// the buttons at the top.
import { panelSet } from "@fathom/ui/panels"

/** Off by default: the log, or the map in its place, with the spots beside it. */
export const PANELS = panelSet("fathomlogger.workspace", [
  { id: "map", name: "Map", place: "middle", shown: true },
  { id: "log", name: "Log", place: "middle", shown: true },
  { id: "spots", name: "Spots", place: "right", shown: true },
  { id: "bands", name: "Band activity", place: "right", shown: false },
  { id: "alerts", name: "Alerts", place: "right", shown: true },
  { id: "decodes", name: "Decodes", place: "left", shown: false },
  { id: "confirm", name: "Confirmations", place: "left", shown: false },
])
export type PanelId = (typeof PANELS)["ids"][number]

// The buttons at the top of the window.
export const BUTTONS = [["map", "Map"], ["activity", "Activity"], ["contest", "Contest"], ["awards", "Awards"], ["correct", "Correct"], ["qsl", "QSL"], ["shared", "Shared log"]] as const
export type ButtonId = (typeof BUTTONS)[number][0]
export type Buttons = { order: ButtonId[]; hidden: ButtonId[] }
const every: ButtonId[] = BUTTONS.map(([id]) => id)
export const USUAL_BUTTONS: Buttons = { order: every, hidden: [] }
const BUTTONS_KEY = "fathomlogger.buttons"

export function readButtons(store: Pick<Storage, "getItem">): Buttons {
  try {
    const saved = JSON.parse(store.getItem(BUTTONS_KEY) ?? "null") as Partial<Buttons> | null
    if (!saved || !Array.isArray(saved.order)) return USUAL_BUTTONS
    const known = saved.order.filter((id) => every.includes(id))
    return { order: [...new Set([...known, ...every])], hidden: every.filter((id) => Array.isArray(saved.hidden) && saved.hidden.includes(id)) }
  } catch {
    return USUAL_BUTTONS
  }
}
export const saveButtons = (store: Pick<Storage, "setItem">, all: Buttons): void => store.setItem(BUTTONS_KEY, JSON.stringify(all))

export function moveButton(all: Buttons, id: ButtonId, step: -1 | 1): Buttons {
  const at = all.order.indexOf(id)
  const to = at + step
  if (to < 0 || to >= all.order.length) return all
  const order = [...all.order]
  ;[order[at], order[to]] = [order[to]!, order[at]!]
  return { ...all, order }
}
