// An unassisted contest entry, switched on in FathomLogger. While it lasts this
// window shows no spots and no copied text or calls. The waterfall stays.
import type { Analysis } from "./types"

export type ContestView = { contest: string; unassisted: boolean; silent: boolean }

type Invoke = (command: string, args?: object) => Promise<unknown>

const invoker = (): Invoke | null => (globalThis as { __TAURI__?: { core?: { invoke?: Invoke } } }).__TAURI__?.core?.invoke ?? null

export async function readContest(): Promise<ContestView | null> {
  try {
    return ((await invoker()?.("contest_view")) as ContestView | undefined) ?? null
  } catch {
    return null
  }
}

/** Only works once the logger went away. */
export async function showAgain(): Promise<void> {
  await invoker()?.("contest_show_again")
}

export const sameContest = (a: ContestView | null, b: ContestView | null) =>
  a?.contest === b?.contest && a?.unassisted === b?.unassisted && a?.silent === b?.silent

/** The live picture without anything that the decoder read. */
export function withoutCopy(analysis: Analysis | null): Analysis | null {
  return analysis && (analysis.spots.length || analysis.channels.length) ? { ...analysis, spots: [], channels: [] } : analysis
}

/** What the banner says. */
export function unassistedWords(view: ContestView): string {
  const held = `Unassisted entry${view.contest ? ` in ${view.contest}` : ""}: spots and copied text are hidden, and no spot is sent.`
  return view.silent ? `${held} FathomLogger went away. They stay hidden until you say otherwise.` : `${held} Switch it off in FathomLogger.`
}
