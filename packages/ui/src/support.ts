// A report for someone who helps with a problem. It says how an app is set
// and what went wrong, and nothing about who the operator is, whom they work
// or where. Nothing is sent: the operator reads it and passes it on.

/** One part of an app. A problem is cleaned before it is written. */
export type Part = { name: string; on?: boolean; waiting?: number; failed?: number; problem?: string | null }
/** What tells this operator or computer: calls, names, grids, files. */
export type Known = readonly (string | null | undefined)[]

/** Take out what tells a person, a place or a computer. It works by patterns, so the operator reads the rest. */
export function redact(text: string, known: Known = []): string {
  let said = text
  for (const own of [...known].filter((k): k is string => !!k && k.trim().length > 2).sort((a, b) => b.length - a.length)) {
    said = said.replaceAll(new RegExp(own.trim().replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi"), "[own]")
  }
  return said
    .replace(/\bhttps?:\/\/\S+/gi, "[address]")
    .replace(/[^\s@"']+@[^\s@"']+/g, "[mail]")
    .replace(/[A-Za-z]:\\[^"'\n]+|\\\\[^"'\n]+|(?<![\w/])\/(?:[^\s/"']+\/)+[^\s"']*/g, "[file]")
    .replace(/\[[0-9a-f:]*:[0-9a-f:]+\](?::\d+)?|\b\d{1,3}(?:\.\d{1,3}){3}(?::\d+)?\b/gi, "[address]")
    .replace(/\b[A-R]{2}\d{2}(?:[A-X]{2})?\b/gi, "[grid]")
    .replace(/\b(?:[A-Z0-9]{1,4}\/)?(?:[A-Z]{1,2}|\d[A-Z]{1,2}|[A-Z]\d)\d{1,4}[A-Z]{1,4}(?:\/[A-Z0-9]{1,4})*\b/gi, "[call]")
}

const partText = (p: Part, known: Known) => `- ${p.name}: ${[
  p.on === undefined ? (p.waiting || p.failed || p.problem ? "" : "no problem") : p.on ? "on" : "off",
  p.waiting ? `${p.waiting} waiting` : "",
  p.failed ? `${p.failed} failed` : "",
  p.problem ? `problem: ${redact(p.problem, known)}` : "",
].filter(Boolean).join(", ")}`

/** The report. `facts` are written as they are, so they hold nothing of the operator's own. */
export function reportText(o: {
  /** `FathomLogger 0.1.0`, and the system when it is known. */
  app: string
  now: number
  /** The browser, as it names itself. */
  engine: string
  facts: readonly (readonly [string, string])[]
  parts: readonly Part[]
  known?: Known
}): string {
  return [
    o.app,
    `Made ${new Date(o.now).toISOString().slice(0, 16).replace("T", " ")} UTC`,
    `Window: ${o.engine}`,
    ...o.facts.map(([name, value]) => `${name}: ${value}`),
    "",
    ...o.parts.map((p) => partText(p, o.known ?? [])),
    ...(o.parts.length ? [""] : []),
    "What happened (write it here):",
    "",
  ].join("\n")
}
