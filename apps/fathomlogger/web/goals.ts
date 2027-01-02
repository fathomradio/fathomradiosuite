// Award goals the operator follows, such as 100 entities confirmed or 50 on
// one band. Each is counted from the same lists as the Needed view.

import type { AwardSlot, AwardSlots, SlotAward } from "./api.ts"
import { BANDS } from "./bandmap.ts"
import { modeGroup, type ModeGroup, type SpotRow } from "./bus.ts"
import { SLOT_AWARDS } from "./slots.ts"

export type Goal = {
  award: SlotAward
  /** One band, or empty for every band together. */
  band: string
  /** One kind of mode, or empty for all. */
  mode: ModeGroup | ""
  /** How many are needed. */
  target: number
  paused: boolean
}

/** What to suggest for each list. The operator can change it. */
export const TARGETS: Record<SlotAward, number> = {
  dxcc: 100, was: 50, waz: 40, ituz: 50, continents: 6, provinces: 10, counties: 500, usgrids: 488, prefixes: 300,
  grids: 100, iota: 100, parks: 100, summits: 100,
}

export const MODES = ["CW", "Phone", "Digital"] as const

const KEY = "fathomlogger.awards.goals"
const wholeTarget = (n: unknown): n is number => typeof n === "number" && Number.isInteger(n) && n >= 1 && n <= 99_999
const same = (a: Goal, b: Goal) => a.award === b.award && a.band === b.band && a.mode === b.mode && a.target === b.target

/** Saved goals. One that cannot be read is left out. */
export function readGoals(store: Pick<Storage, "getItem">): Goal[] {
  try {
    const saved: unknown = JSON.parse(store.getItem(KEY) ?? "[]")
    if (!Array.isArray(saved)) return []
    return saved.reduce<Goal[]>((kept, g: Partial<Goal> | null) => {
      const good = g && SLOT_AWARDS.some(([a]) => a === g.award) && (g.band === "" || (g.band ?? "?") in BANDS) && wholeTarget(g.target)
      return good ? addGoal(kept, { award: g.award!, band: g.band!, mode: MODES.find((m) => m === g.mode) ?? "", target: g.target!, paused: g.paused === true }) : kept
    }, [])
  } catch {
    return []
  }
}

export function saveGoals(store: Pick<Storage, "setItem">, goals: Goal[]): void {
  store.setItem(KEY, JSON.stringify(goals))
}

/** `goals` with one more, once. */
export function addGoal(goals: Goal[], goal: Goal): Goal[] {
  return goals.some((g) => same(g, goal)) ? goals : [...goals, goal]
}

export function goalName(goal: Goal): string {
  const award = SLOT_AWARDS.find(([a]) => a === goal.award)![1]
  return `${goal.target} ${award}${goal.band || goal.mode ? ` on ${[goal.band, goal.mode].filter(Boolean).join(" ")}` : ""}`
}

export type Progress = {
  workedKeys: Set<string>
  confirmedKeys: Set<string>
  worked: string[]
  confirmed: string[]
  /** `complete` is everything there is, not only the target. */
  state: "progress" | "worked" | "qualified" | "complete"
}

const needsNoCard = (goal: Goal) => goal.award === "parks" || goal.award === "summits"

/** How far a goal is. Credit a sponsor granted counts as confirmed, on every band together only. */
export function progressOf(goal: Goal, list: AwardSlots): Progress {
  // Worked all continents asks for six, and Antarctica is not one of them.
  const slots = goal.award === "continents" ? list.slots.filter((s) => s.key !== "AN") : list.slots
  const at = list.bands.indexOf(goal.band)
  const cell = (s: AwardSlot) => (at < 0 ? null : s.cells[at])
  const worked = slots.filter((s) => (goal.band ? cell(s) !== null : s.worked))
  // A park or summit needs no confirmation. Credit does not say which mode it was for.
  const confirmed = needsNoCard(goal) ? worked : slots.filter((s) => (goal.band ? cell(s) === true : s.confirmed || (s.granted && !goal.mode)))
  const all = list.complete && slots.length > 0 && confirmed.length === slots.length
  const enough = (of: AwardSlot[]) => of.length >= goal.target
  return {
    workedKeys: new Set(worked.map((s) => s.key)),
    confirmedKeys: new Set(confirmed.map((s) => s.key)),
    worked: worked.map((s) => s.name),
    confirmed: confirmed.map((s) => s.name),
    state: all && enough(confirmed) ? "complete" : enough(confirmed) ? "qualified" : enough(worked) ? "worked" : "progress",
  }
}

export const STATES: Record<Progress["state"], string> = {
  progress: "In progress",
  worked: "Worked, not yet confirmed",
  qualified: "Enough confirmed",
  complete: "All confirmed",
}

/** Which list a goal needs. Goals that share one are counted together. */
export const listOf = (goal: Goal) => `${goal.award} ${goal.mode}`

/** What a spot would count for in an award, as the lists name it. A spot does not give a county. */
function keysOf(award: SlotAward, s: SpotRow): string[] {
  const one = (value: string | number | null | undefined) => (value ? [String(value)] : [])
  const at = (program: string) => s.activations.flatMap((a) => (a.program === program ? one(a.reference) : []))
  switch (award) {
    case "dxcc": return one(s.dxcc)
    case "waz": return one(s.cqZone)
    case "ituz": return one(s.ituZone)
    case "continents": return s.continent === "AN" ? [] : one(s.continent)
    case "prefixes": return one(s.prefix)
    case "grids": case "usgrids": return one(s.grid?.slice(0, 4).toUpperCase())
    case "parks": return at("POTA")
    case "summits": return at("SOTA")
    default: return []
  }
}

/**
 * The goals that working a spot would bring closer. A goal with enough
 * confirmed asks for nothing more. `confirmed` goes on until each is confirmed.
 */
export function goalsFor(s: SpotRow, goals: { goal: Goal; progress: Progress }[], confirmed: boolean): string[] {
  return goals
    .filter(({ goal, progress }) => {
      if (progress.state === "qualified" || progress.state === "complete") return false
      if ((goal.band && goal.band !== s.band) || (goal.mode && goal.mode !== modeGroup(s.mode))) return false
      const done = confirmed ? progress.confirmedKeys : progress.workedKeys
      return keysOf(goal.award, s).some((key) => !done.has(key))
    })
    .map(({ goal }) => goalName(goal))
}
