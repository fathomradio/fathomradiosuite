// What a recovery folder on a stick holds, in words.

import type { Recovery } from "./api.ts"
import { LISTS } from "./lists.ts"

const count = (n: number, one: string) => `${n.toLocaleString("en-US")} ${one}${n === 1 ? "" : "s"}`

/** Whether a spare computer could go on from it, and what it has. */
export function recoveryLines(found: Recovery): { good: boolean; lines: string[] } {
  const lines = [found.contacts === null ? "No log that can be read" : count(found.contacts, "contact")]
  if (found.lacks > 0) lines.push(`${count(found.lacks, "contact")} of this log ${found.lacks === 1 ? "is" : "are"} not on it. Make a new one`)
  lines.push(found.station ? `Station ${found.station}` : "No station")
  const lists = found.lists.map((kind) => LISTS[kind].name)
  if (found.countries) lists.unshift("Country file")
  if (lists.length) lines.push(lists.join(", "))
  lines.push(found.programs.length ? `Installers: ${found.programs.join(", ")}` : "No installers. The spare computer needs FathomLogger on it already")
  if (found.damaged.length) lines.push(`Missing or damaged: ${found.damaged.join(", ")}`)
  return { good: found.contacts !== null && !found.damaged.length && !found.lacks, lines }
}
