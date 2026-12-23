// Award goals the operator follows, such as 100 entities confirmed or 50 on
// one band. Each is counted from the same lists as the Needed view.

import type { AwardSlot, AwardSlots, SlotAward } from "./api.ts"
import { BANDS } from "./bandmap.ts"
import { SLOT_AWARDS } from "./slots.ts"

export type Goal = {
  award: SlotAward
  /** One band, or empty for every band together. */
  band: string
  /** How many are needed. */
  target: number
  paused: boolean
}

/** What to suggest for each list. The operator can change it. */
export const TARGETS: Record<SlotAward, number> = {
  dxcc: 100, was: 50, waz: 40, ituz: 50, continents: 6, provinces: 10, counties: 500, prefixes: 300,
}

const KEY = "fathomlogger.awards.goals"
const wholeTarget = (n: unknown): n is number => typeof n === "number" && Number.isInteger(n) && n >= 1 && n <= 99_999
const same = (a: Goal, b: Goal) => a.award === b.award && a.band === b.band && a.target === b.target

/** Saved goals. One that cannot be read is left out. */
export function readGoals(store: Pick<Storage, "getItem">): Goal[] {
  try {
    const saved: unknown = JSON.parse(store.getItem(KEY) ?? "[]")
    if (!Array.isArray(saved)) return []
    return saved.reduce<Goal[]>((kept, g: Partial<Goal> | null) => {
      const good = g && SLOT_AWARDS.some(([a]) => a === g.award) && (g.band === "" || (g.band ?? "?") in BANDS) && wholeTarget(g.target)
      return good ? addGoal(kept, { award: g.award!, band: g.band!, target: g.target!, paused: g.paused === true }) : kept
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
  return `${goal.target} ${award}${goal.band ? ` on ${goal.band}` : ""}`
}

export type Progress = {
  worked: string[]
  confirmed: string[]
  /** `complete` is everything there is, not only the target. */
  state: "progress" | "worked" | "qualified" | "complete"
}

/** How far a goal is. Credit a sponsor granted counts as confirmed, on every band together only. */
export function progressOf(goal: Goal, list: AwardSlots): Progress {
  // Worked all continents asks for six, and Antarctica is not one of them.
  const slots = goal.award === "continents" ? list.slots.filter((s) => s.key !== "AN") : list.slots
  const at = list.bands.indexOf(goal.band)
  const cell = (s: AwardSlot) => (at < 0 ? null : s.cells[at])
  const confirmed = slots.filter((s) => (goal.band ? cell(s) === true : s.confirmed || s.granted))
  const worked = slots.filter((s) => (goal.band ? cell(s) !== null : s.worked))
  const all = list.complete && slots.length > 0 && confirmed.length === slots.length
  const enough = (of: AwardSlot[]) => of.length >= goal.target
  return {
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
