// Several panels at once, where the operator put them. Off by default: the
// log, or the map in its place, with the spots beside it.

export const PANELS = [
  ["log", "Log"], ["map", "Map"], ["spots", "Spots"], ["bands", "Band activity"], ["decodes", "Decodes"], ["alerts", "Alerts"], ["confirm", "Confirmations"],
] as const
export type PanelId = (typeof PANELS)[number][0]
export const PLACES = [["left", "Left"], ["middle", "Middle"], ["right", "Right"], ["bottom", "Bottom"], ["float", "Floating"]] as const
export type Place = (typeof PLACES)[number][0]
export type Side = "left" | "right" | "bottom"

export type Panel = {
  id: PanelId
  place: Place
  shown: boolean
  /** Only its heading is shown. */
  rolled: boolean
  /** Where it floats, in pixels of the workspace. */
  x: number
  y: number
  w: number
  h: number
}
export type Workspace = {
  on: boolean
  /** In the order they stand in a column. */
  panels: Panel[]
  /** Percent of the workspace. */
  left: number
  right: number
  bottom: number
}

const panel = (id: PanelId, place: Place, shown: boolean, at = 0): Panel => ({ id, place, shown, rolled: false, x: 40 + 30 * at, y: 40 + 30 * at, w: 480, h: 320 })
export const USUAL: Workspace = {
  on: false,
  panels: [
    panel("map", "middle", true, 0), panel("log", "middle", true, 1), panel("spots", "right", true, 2), panel("bands", "right", false, 3),
    panel("alerts", "right", true, 4), panel("decodes", "left", false, 5), panel("confirm", "left", false, 6),
  ],
  left: 25, right: 35, bottom: 30,
}

/** Smaller cannot be read, and larger leaves nothing for the rest. */
const LEAST = 12
const MOST = 45
export const FLOAT_LEAST = { w: 220, h: 120 }

const number = (value: unknown, usual: number) => (typeof value === "number" && Number.isFinite(value) ? value : usual)
const part = (value: unknown, usual: number) => Math.min(MOST, Math.max(LEAST, number(value, usual)))

/** What was kept, with whatever cannot be used put right. Every panel is in it once. */
export function readWorkspace(store: Pick<Storage, "getItem">): Workspace {
  try {
    const saved = JSON.parse(store.getItem(KEY) ?? "null") as Partial<Workspace> | null
    if (!saved || !Array.isArray(saved.panels)) return USUAL
    const seen = new Set<PanelId>()
    const kept = saved.panels.flatMap((p: Partial<Panel> | null) => {
      const usual = USUAL.panels.find((u) => u.id === p?.id)
      if (!p || !usual || seen.has(usual.id)) return []
      seen.add(usual.id)
      return [{
        id: usual.id,
        place: PLACES.find(([place]) => place === p.place)?.[0] ?? usual.place,
        shown: p.shown === true,
        rolled: p.rolled === true,
        x: Math.max(0, number(p.x, usual.x)), y: Math.max(0, number(p.y, usual.y)),
        w: Math.max(FLOAT_LEAST.w, number(p.w, usual.w)), h: Math.max(FLOAT_LEAST.h, number(p.h, usual.h)),
      }]
    })
    return {
      on: saved.on === true,
      panels: [...kept, ...USUAL.panels.filter((p) => !seen.has(p.id)).map((p) => ({ ...p, shown: false }))],
      left: part(saved.left, USUAL.left), right: part(saved.right, USUAL.right), bottom: part(saved.bottom, USUAL.bottom),
    }
  } catch {
    return USUAL
  }
}
const KEY = "fathomlogger.workspace"
export const saveWorkspace = (store: Pick<Storage, "setItem">, all: Workspace): void => store.setItem(KEY, JSON.stringify(all))

export const change = (all: Workspace, id: PanelId, to: Partial<Omit<Panel, "id">>): Workspace => ({
  ...all, panels: all.panels.map((p) => (p.id === id ? { ...p, ...to } : p)),
})

/** `id` one place up or down among the shown panels of its column. */
export function shift(all: Workspace, id: PanelId, step: -1 | 1): Workspace {
  const of = all.panels.find((p) => p.id === id)!
  const column = all.panels.filter((p) => p.shown && p.place === of.place)
  const other = column[column.indexOf(of) + step]
  if (!other || !of.shown) return all
  return { ...all, panels: all.panels.map((p) => (p === of ? other : p === other ? of : p)) }
}

export const resize = (all: Workspace, side: Side, to: number): Workspace => ({ ...all, [side]: part(to, all[side]) })

/** A panel dropped at `x`, `y` in a workspace of this size keeps its heading in reach. */
export function moved(all: Workspace, id: PanelId, x: number, y: number, size: { w: number; h: number }): Workspace {
  const fit = (at: number, room: number) => Math.round(Math.max(0, Math.min(at, room)))
  return change(all, id, { x: fit(x, size.w - 80), y: fit(y, size.h - 32) })
}

export const inPlace = (all: Workspace, place: Place): Panel[] => all.panels.filter((p) => p.shown && p.place === place)
/** The panels in the order a key goes through them: left, middle, right, bottom, floating. */
export const walk = (all: Workspace): PanelId[] => ["left", "middle", "right", "bottom", "float"].flatMap((place) => inPlace(all, place as Place).map((p) => p.id))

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
