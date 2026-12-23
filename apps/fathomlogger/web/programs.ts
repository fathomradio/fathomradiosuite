import type { OtherProgram, ProgramView } from "./api.ts"

export const FORMS = [
  ["adif", "ADIF text"],
  ["wsjtx", "As WSJT-X does"],
] as const satisfies readonly (readonly [OtherProgram["form"], string])[]

export const TAKES = [
  ["all", "All"],
  ["contest", "Contest only"],
  ["other", "All but contests"],
] as const satisfies readonly (readonly [OtherProgram["takes"], string])[]

export const NEW_PROGRAM: OtherProgram = { name: "", address: "127.0.0.1:2333", form: "adif", takes: "all", on: false, fromWsjtx: false }

/** How sending to a program goes. A datagram is never confirmed, and it says so. */
export function programNote(p: ProgramView): string {
  if (p.problem) return p.problem
  if (p.sent) return `${p.sent} sent since the start. The program does not confirm them`
  return p.on ? "Waiting for the next contact" : "Off"
}
