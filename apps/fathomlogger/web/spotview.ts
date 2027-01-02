// How the spots are laid out, the choices kept for each band, and what a
// right click on a spot offers.

import { type LatLon } from "@fathom/map/geo"
import type { Show } from "./activations.ts"
import { modeGroup, type RigView, type SpotRow } from "./bus.ts"
import { radioTarget } from "./tuning.ts"
import { reach, stateOf, type SortBy } from "./columns.ts"
import { ignoreChoices, type Feed, type Ignore, type RosterRow, type Watch } from "./rules.ts"

export const LOOKS = [["list", "List"], ["tiles", "Tiles"], ["band", "Band map"]] as const
export type Look = (typeof LOOKS)[number][0]

/** What a tile says of the entity. */
export const TILE_ENTITY = [["name", "Flag and name"], ["flag", "Flag"], ["prefix", "Prefix"], ["", "Nothing"]] as const
export type TileEntity = (typeof TILE_ENTITY)[number][0]

/** The part that is remembered. */
export type SpotView = {
  look: Look
  /** Every control, or one line. */
  controls: boolean
  onTop: boolean
  /** Keep the kind of mode, the feed and what is shown for each band by itself. */
  perBand: boolean
  /** A bar for each band shows how many stations are on it. */
  bars: boolean
  /** Beside them, what PSK Reporter says is heard around the station. */
  around: boolean
  entity: TileEntity
  /** Start over when the radio changes band. */
  clearOnBand: boolean
  /** Hold the list still while the pointer is on it. */
  hold: boolean
  /** What the own receiver hears comes before the rest. */
  heardFirst: boolean
}
export const USUAL_VIEW: SpotView = { look: "list", controls: true, onTop: false, perBand: false, bars: false, around: false, entity: "name", clearOnBand: false, hold: false, heardFirst: false }

const KEY = "fathomlogger.spots.look"
/** Where the choice between list and band map was kept before. */
const OLD_KEY = "fathomlogger.spots.view"

export function readView(store: Pick<Storage, "getItem">): SpotView {
  const old: SpotView = { ...USUAL_VIEW, look: store.getItem(OLD_KEY) === "band" ? "band" : "list" }
  try {
    const saved = JSON.parse(store.getItem(KEY) ?? "null") as Partial<SpotView> | null
    if (!saved) return old
    return {
      look: LOOKS.find(([l]) => l === saved.look)?.[0] ?? "list",
      controls: saved.controls !== false,
      onTop: saved.onTop === true,
      perBand: saved.perBand === true,
      bars: saved.bars === true,
      around: saved.around === true,
      clearOnBand: saved.clearOnBand === true,
      hold: saved.hold === true,
      heardFirst: saved.heardFirst === true,
      entity: TILE_ENTITY.find(([e]) => e === saved.entity)?.[0] ?? "name",
    }
  } catch {
    return old
  }
}

export const saveView = (store: Pick<Storage, "setItem">, view: SpotView): void => store.setItem(KEY, JSON.stringify(view))

/** The filters above the spots. They last until the window closes, so none hides spots unnoticed next time. */
export type Choice = { mode: string; show: Show; feed: Feed }
export const EVERY_SPOT: Choice = { mode: "", show: "all", feed: "" }
/** By band, with "" for all bands together. */
export type Choices = Record<string, Choice>

const slot = (perBand: boolean, band: string) => (perBand ? band : "")
export const choiceOf = (all: Choices, perBand: boolean, band: string): Choice => all[slot(perBand, band)] ?? EVERY_SPOT
export const withChoice = (all: Choices, perBand: boolean, band: string, change: Partial<Choice>): Choices => ({
  ...all,
  [slot(perBand, band)]: { ...choiceOf(all, perBand, band), ...change },
})

/** Whether the radio is on the spot's frequency. A reading that is old says nothing. */
export function onRadio(spot: Pick<SpotRow, "freqHz" | "mode" | "decode">, rig: RigView | null): boolean {
  if (!rig || rig.stale) return false
  return Math.abs(rig.freqHz - radioTarget(spot).freqHz) <= (modeGroup(spot.mode) === "Phone" ? 1500 : 500)
}

export type SpotAction = { label: string } & (
  | { kind: "draft" | "tune" | "map" }
  | { kind: "lookup"; call: string }
  | { kind: "correct"; call: string }
  | { kind: "fill"; program: string }
  | { kind: "copy"; text: string }
  | { kind: "log"; query: string }
  | { kind: "watch"; field: Watch["field"]; text: string }
  | { kind: "ignore"; ignore: Ignore }
  | { kind: "aim"; azimuth: number; longPath: boolean }
  | { kind: "flash"; entity: string }
  | { kind: "pass"; to: string | null; name: string }
)

/** A skimmer or node by its plain call. */
const spotterCall = (s: RosterRow) => s.reporter.replace(/-(#|\d+)$/, "")

/** What can be done with a spot, starting with what suits the cell. */
export function spotActions(s: RosterRow, cell: SortBy, home: LatLon | null, decoders: string[] = [], others: { id: string | null; name: string }[] = []): SpotAction[] {
  const copy = (text: string): SpotAction => ({ kind: "copy", text, label: `Copy ${text}` })
  const log = (query: string, what: string): SpotAction => ({ kind: "log", query, label: `Contacts with ${what}` })
  const watch = (field: Watch["field"], text: string): SpotAction => ({ kind: "watch", field, text, label: `Watch for ${text}` })
  const ignore = (field: Ignore["field"], what = ""): SpotAction[] =>
    ignoreChoices(s).filter((i) => i.field === field).map((i) => ({ kind: "ignore", ignore: i, label: `Ignore ${what}${i.text}` }))
  const grid = s.grid?.slice(0, 4).toUpperCase()
  const own = (): SpotAction[] => {
    switch (cell) {
      case "entity": case "continent":
        if (!s.entity) return []
        return [
          ...(s.dxcc ? [log(`dxcc:${s.dxcc}`, s.entity)] : []),
          { kind: "flash", entity: s.entity, label: `Point out ${s.entity} in the list` },
          watch("entity", s.entity), ...ignore("entity"),
        ]
      case "zone": return s.cqZone ? [log(`cqz:${s.cqZone}`, `CQ zone ${s.cqZone}`), ...ignore("zone", "CQ zone ")] : []
      case "itu": return s.ituZone ? [log(`ituz:${s.ituZone}`, `ITU zone ${s.ituZone}`)] : []
      case "state": {
        const state = stateOf(s)?.state
        return state ? [log(`state:${state}`, state)] : []
      }
      case "county":
        return (s.counties ?? []).map((c) => log(`county:${c.replaceAll(" ", "_")}`, c.replace(",", ", ")))
      case "prefix": return s.prefix ? [log(`prefix:${s.prefix}`, `prefix ${s.prefix}`), copy(s.prefix)] : []
      case "grid": case "km": case "bearing": return grid ? [log(`grid:${grid}`, grid), copy(s.grid!), watch("grid", grid), ...ignore("grid")] : []
      case "refs":
        return s.activations.flatMap((a) => (a.reference ? [log(a.program === "WWFF" ? a.reference : `${a.program === "SOTA" ? "summit" : "park"}:${a.reference}`, a.reference), copy(a.reference), watch("reference", a.reference)] : []))
      case "spotter": return [copy(s.reporter), { kind: "lookup", call: spotterCall(s), label: `Look up ${spotterCall(s)}` }, watch("spotter", spotterCall(s)), ...ignore("spotter", "spots by ")]
      case "to": return s.decode?.to ? [copy(s.decode.to), watch("to", s.decode.to), log(`call:${s.decode.to}`, s.decode.to)] : []
      case "comment": case "mode": return [...(s.comment ? [copy(s.comment)] : []), ...ignore("cq", "CQ "), ...ignore("cqFrom", "directed CQs from ")]
      case "mhz": case "band": return [copy(s.mhz)]
      default: return []
    }
  }
  const first = own()
  const call = [log(`call:${s.call}`, s.call), copy(s.call), watch("call", s.call), ...ignore("call")]
  const way = reach(s, home)?.bearing
  const aim: SpotAction[] = way === null || way === undefined ? [] : [
    { kind: "aim", azimuth: way, longPath: false, label: `Point the antenna to ${way}°` },
    { kind: "aim", azimuth: (way + 180) % 360, longPath: true, label: `Point the long way, ${(way + 180) % 360}°` },
  ]
  return [
    { kind: "draft", label: "Draft for logging and messages" },
    ...(s.maybe ? [{ kind: "correct", call: s.maybe, label: `Draft as ${s.maybe}` } as const] : []),
    { kind: "tune", label: `Tune to ${s.mhz}` },
    ...decoders.map((program): SpotAction => ({ kind: "fill", program, label: `Fill in at ${program}` })),
    ...others.map(({ id, name }): SpotAction => ({ kind: "pass", to: id, name, label: `Pass to ${name}` })),
    ...(first.length ? first : call),
    { kind: "lookup", call: s.call, label: `Look up ${s.call}` },
    { kind: "map", label: "Show on the map" },
    ...aim,
  ]
}
