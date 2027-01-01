import type { FileView, LogbookService, LogFile } from "./api.ts"

/** The choices for each log file. */
export const WHEN = [
  ["atStart", "Open when FathomLogger starts"],
  ["onConnect", "Open when another app connects"],
  ["onChange", "Keep reading new contacts while open"],
  ["toolbar", "Button in the top bar"],
  ["add", "Add what is missing to my log"],
  ["send", "and queue it for uploads"],
] as const satisfies readonly (readonly [keyof LogFile, string])[]

const counted = (n: number, one: string, more = `${one}s`) => `${n} ${n === 1 ? one : more}`

/** What was read from a file. */
export function logFileNote(f: FileView): string {
  const fetched = f.fetchedMs ? [`fetched ${new Date(f.fetchedMs).toISOString().slice(0, 16).replace("T", " ")} UTC`] : []
  if (f.contacts === null) return ["Not loaded", ...fetched].join(", ")
  return [
    counted(f.contacts, "contact"),
    f.missing ? `${f.missing} not in this log` : "all in this log",
    ...(f.unread ? [`${counted(f.unread, "record")} could not be read`] : []),
    ...fetched,
  ].join(", ")
}

/** The services that give a whole logbook. */
export const LOGBOOKS = [["qrz", "QRZ Logbook"], ["club_log", "Club Log"]] as const satisfies readonly (readonly [LogbookService, string])[]

/** Apps that joined since `before`. Losing one is no news. */
export const joined = (before: string[], now: string[]): boolean => now.some((peer) => !before.includes(peer))
