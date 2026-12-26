// Several panels at once, where the operator put them. An app names its
// panels once with `panelSet`. The view is in `workspace.tsx`.

export const PLACES = [["left", "Left"], ["middle", "Middle"], ["right", "Right"], ["bottom", "Bottom"], ["float", "Floating"], ["window", "Own window"]] as const
export type Place = (typeof PLACES)[number][0]
export type Side = "left" | "right" | "bottom"
/** Where a panel can be docked. */
export type Dock = Exclude<Place, "float" | "window">

export type Box = { x: number; y: number; w: number; h: number }
export type Panel<Id extends string = string> = Box & {
  id: Id
  place: Place
  shown: boolean
  /** Only its heading is shown. */
  rolled: boolean
  /** Its own window on the screen, once it had one. */
  screen: Box | null
}
export type Workspace<Id extends string = string> = {
  on: boolean
  /** In the order they stand in a column. */
  panels: Panel<Id>[]
  /** Percent of the workspace. */
  left: number
  right: number
  bottom: number
}

/** The panels of one app. */
export type PanelSet<Id extends string> = {
  ids: readonly Id[]
  name: (id: Id) => string
  usual: Workspace<Id>
  /** What was kept, with whatever cannot be used put right. Every panel is in it once. */
  read: (store: Pick<Storage, "getItem">) => Workspace<Id>
  save: (store: Pick<Storage, "setItem">, all: Workspace<Id>) => void
}

/** Smaller cannot be read, and larger leaves nothing for the rest. */
const LEAST = 12
const MOST = 45
export const FLOAT_LEAST = { w: 220, h: 120 }

const number = (value: unknown, usual: number) => (typeof value === "number" && Number.isFinite(value) ? value : usual)
const part = (value: unknown, usual: number) => Math.min(MOST, Math.max(LEAST, number(value, usual)))
const fits = (w: number, h: number) => ({ w: Math.max(FLOAT_LEAST.w, w), h: Math.max(FLOAT_LEAST.h, h) })

function readScreen(value: unknown): Box | null {
  const box = value as Partial<Box> | null
  if (!box || ![box.x, box.y, box.w, box.h].every((n) => typeof n === "number" && Number.isFinite(n))) return null
  return { x: box.x!, y: box.y!, ...fits(box.w!, box.h!) }
}

/**
 * `list` has each panel with its name, its usual place and whether it is
 * shown at first, in the order they stand.
 */
export function panelSet<const Id extends string>(
  key: string,
  list: readonly { id: Id; name: string; place: Dock; shown: boolean }[],
  sizes: { left?: number; right?: number; bottom?: number } = {},
): PanelSet<Id> {
  const usual: Workspace<Id> = {
    on: false,
    panels: list.map(({ id, place, shown }, at) => ({ id, place, shown, rolled: false, x: 40 + 30 * at, y: 40 + 30 * at, w: 480, h: 320, screen: null })),
    left: sizes.left ?? 25, right: sizes.right ?? 35, bottom: sizes.bottom ?? 30,
  }
  return {
    ids: list.map((p) => p.id),
    name: (id) => list.find((p) => p.id === id)!.name,
    usual,
    read(store) {
      try {
        const saved = JSON.parse(store.getItem(key) ?? "null") as Partial<Workspace> | null
        if (!saved || !Array.isArray(saved.panels)) return usual
        const seen = new Set<Id>()
        const kept = saved.panels.flatMap((p: Partial<Panel> | null) => {
          const own = usual.panels.find((u) => u.id === p?.id)
          if (!p || !own || seen.has(own.id)) return []
          seen.add(own.id)
          return [{
            id: own.id,
            place: PLACES.find(([place]) => place === p.place)?.[0] ?? own.place,
            shown: p.shown === true,
            rolled: p.rolled === true,
            x: Math.max(0, number(p.x, own.x)), y: Math.max(0, number(p.y, own.y)),
            ...fits(number(p.w, own.w), number(p.h, own.h)),
            screen: readScreen(p.screen),
          }]
        })
        return {
          on: saved.on === true,
          // A panel that is new since then does not come up by itself.
          panels: [...kept, ...usual.panels.filter((p) => !seen.has(p.id)).map((p) => ({ ...p, shown: false }))],
          left: part(saved.left, usual.left), right: part(saved.right, usual.right), bottom: part(saved.bottom, usual.bottom),
        }
      } catch {
        return usual
      }
    },
    save: (store, all) => store.setItem(key, JSON.stringify(all)),
  }
}

export const change = <Id extends string>(all: Workspace<Id>, id: Id, to: Partial<Omit<Panel, "id">>): Workspace<Id> => ({
  ...all, panels: all.panels.map((p) => (p.id === id ? { ...p, ...to } : p)),
})

/** `id` one place up or down among the shown panels of its column. */
export function shift<Id extends string>(all: Workspace<Id>, id: Id, step: -1 | 1): Workspace<Id> {
  const of = all.panels.find((p) => p.id === id)!
  const column = all.panels.filter((p) => p.shown && p.place === of.place)
  const other = column[column.indexOf(of) + step]
  if (!other || !of.shown) return all
  return { ...all, panels: all.panels.map((p) => (p === of ? other : p === other ? of : p)) }
}

export const resize = <Id extends string>(all: Workspace<Id>, side: Side, to: number): Workspace<Id> => ({ ...all, [side]: part(to, all[side]) })

/** A panel dropped at `x`, `y` in a workspace of this size keeps its heading in reach. */
export function moved<Id extends string>(all: Workspace<Id>, id: Id, x: number, y: number, size: { w: number; h: number }): Workspace<Id> {
  const fit = (at: number, room: number) => Math.round(Math.max(0, Math.min(at, room)))
  return change(all, id, { x: fit(x, size.w - 80), y: fit(y, size.h - 32) })
}

export const inPlace = <Id extends string>(all: Workspace<Id>, place: Place): Panel<Id>[] => all.panels.filter((p) => p.shown && p.place === place)
/** The panels in the order a key goes through them: left, middle, right, bottom, floating. */
export const walk = <Id extends string>(all: Workspace<Id>): Id[] => (["left", "middle", "right", "bottom", "float"] as const).flatMap((place) => inPlace(all, place).map((p) => p.id))

/** Where a panel goes when it is let go, and what to light up meanwhile. */
export type Drop<Id extends string = string> = { place: Dock; next: { id: Id; after: boolean } | null; box: Box }

/** An edge without a panel takes one that is dropped this near to it, as a part of the workspace. */
const EDGE = 0.12

/**
 * What a panel pulled to `x`, `y` would be dropped on. `docked` are the
 * docked panels with their boxes, all in pixels of the workspace. Nothing for
 * its own place and outside of the workspace.
 */
export function dropAt<Id extends string>(all: Workspace<Id>, id: Id, docked: readonly (Box & { id: Id })[], x: number, y: number, size: { w: number; h: number }): Drop<Id> | null {
  if (x < 0 || y < 0 || x > size.w || y > size.h) return null
  const empty = (place: Place) => !inPlace(all, place).some((p) => p.id !== id)
  const h = size.h
  if (empty("bottom") && y > h * (1 - EDGE)) return { place: "bottom", next: null, box: { x: 0, y: h * (1 - all.bottom / 100), w: size.w, h: (h * all.bottom) / 100 } }
  if (empty("left") && x < size.w * EDGE) return { place: "left", next: null, box: { x: 0, y: 0, w: (size.w * all.left) / 100, h } }
  if (empty("right") && x > size.w * (1 - EDGE)) return { place: "right", next: null, box: { x: size.w * (1 - all.right / 100), y: 0, w: (size.w * all.right) / 100, h } }
  const on = docked.find((b) => x >= b.x && x <= b.x + b.w && y >= b.y && y <= b.y + b.h)
  if (!on) return docked.some((b) => b.id !== id) ? null : { place: "middle", next: null, box: { x: 0, y: 0, ...size } }
  if (on.id === id) return null
  const place = all.panels.find((p) => p.id === on.id)!.place as Dock
  // The panels at the bottom stand side by side.
  const after = place === "bottom" ? x > on.x + on.w / 2 : y > on.y + on.h / 2
  const box = place === "bottom"
    ? { x: on.x + (after ? on.w / 2 : 0), y: on.y, w: on.w / 2, h: on.h }
    : { x: on.x, y: on.y + (after ? on.h / 2 : 0), w: on.w, h: on.h / 2 }
  return { place, next: { id: on.id, after }, box }
}

export function drop<Id extends string>(all: Workspace<Id>, id: Id, { place, next }: Pick<Drop<Id>, "place" | "next">): Workspace<Id> {
  const pulled = { ...all.panels.find((p) => p.id === id)!, place }
  const rest = all.panels.filter((p) => p.id !== id)
  const at = next ? rest.findIndex((p) => p.id === next.id) + (next.after ? 1 : 0) : rest.length
  return { ...all, panels: [...rest.slice(0, at), pulled, ...rest.slice(at)] }
}
