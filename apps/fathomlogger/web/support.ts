// A report for someone who helps with a problem. It says how the app is set
// and what went wrong, and nothing about who the operator is or whom they work.

export type AppFacts = { version: string; os: string; arch: string; contacts: number; path: string }
export type Part = { name: string; on?: boolean; waiting?: number; failed?: number; problem?: string | null }

/** What tells a person, a place or a computer. `known` are this station's own. */
export function redact(text: string, known: readonly (string | null | undefined)[] = []): string {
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

/** Counts say how big the log is, not how it grows from day to day. */
export const about = (n: number) => (n < 100 ? "under 100" : `about ${Number(n.toPrecision(1)).toLocaleString("en-US")}`)

export function supportReport(o: {
  now: number
  facts: AppFacts
  engine: string
  offline: boolean
  station: boolean
  radio: string
  parts: readonly Part[]
  known: readonly (string | null | undefined)[]
}): string {
  const part = (p: Part) => `- ${p.name}: ${[
    p.on === undefined ? (p.waiting || p.failed || p.problem ? "" : "no problem") : p.on ? "on" : "off",
    p.waiting ? `${p.waiting} waiting` : "",
    p.failed ? `${p.failed} failed` : "",
    p.problem ? `problem: ${redact(p.problem, o.known)}` : "",
  ].filter(Boolean).join(", ")}`
  return [
    `FathomLogger ${o.facts.version} on ${o.facts.os} ${o.facts.arch}`,
    `Made ${new Date(o.now).toISOString().slice(0, 16).replace("T", " ")} UTC`,
    `Window: ${o.engine}`,
    `Log: ${about(o.facts.contacts)} contacts`,
    `Internet: ${o.offline ? "switched off in the app" : "allowed"}`,
    `Station program: ${o.station ? "connected" : "not connected"}`,
    `Radio: ${o.radio}`,
    "",
    ...o.parts.map(part),
    "",
    "What happened (write it here):",
    "",
  ].join("\n")
}
