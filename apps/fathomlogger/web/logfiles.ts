import type { FileView, LogFile } from "./api.ts"

/** The choices for each log file. */
export const WHEN = [
  ["atStart", "Load at start"],
  ["onConnect", "Load when an app connects"],
  ["onChange", "Follow while loaded"],
  ["toolbar", "Button in the top bar"],
  ["add", "Add what is missing to my log"],
  ["send", "and queue it for uploads"],
] as const satisfies readonly (readonly [keyof LogFile, string])[]

const counted = (n: number, one: string, more = `${one}s`) => `${n} ${n === 1 ? one : more}`

/** What was read from a file. */
export function logFileNote(f: FileView): string {
  if (f.contacts === null) return "Not loaded"
  return [
    counted(f.contacts, "contact"),
    f.missing ? `${f.missing} not in this log` : "all in this log",
    ...(f.unread ? [`${counted(f.unread, "record")} could not be read`] : []),
  ].join(", ")
}

/** Apps that joined since `before`. Losing one is no news. */
export const joined = (before: string[], now: string[]): boolean => now.some((peer) => !before.includes(peer))
