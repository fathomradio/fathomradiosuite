import { redact, type Known } from "./support.ts"

/** An app's log for diagnosis (`fathom_applog::View`). */
export type LogLines = { file: string; problem: string | null; lines: string[] }

/** The lines for someone who helps. The time of each is kept. */
export const logText = (log: LogLines, known: Known = []): string =>
  log.lines.map((line) => {
    const [, time = "", rest = ""] = /^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ|)(.*)$/s.exec(line) ?? []
    return time + redact(rest, known)
  }).join("\n") + "\n"
