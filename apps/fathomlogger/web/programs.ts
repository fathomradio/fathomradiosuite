import type { ContestLogView, OtherProgram, ProgramView } from "./api.ts"

export const FORMS = [
  ["adif", "ADIF text"],
  ["wsjtx", "As WSJT-X does"],
] as const satisfies readonly (readonly [OtherProgram["form"], string])[]

export const TAKES = [
  ["all", "All"],
  ["contest", "Contest only"],
  ["other", "All but contests"],
] as const satisfies readonly (readonly [OtherProgram["takes"], string])[]

export const NEW_PROGRAM: OtherProgram = { name: "", address: "127.0.0.1:2333", form: "adif", takes: "all", on: false, fromWsjtx: false, fromContestLog: false }

/** How sending to a program goes. A datagram is never confirmed, and it says so. */
export function programNote(p: ProgramView): string {
  if (p.problem) return p.problem
  if (p.sent) return `${p.sent} sent since the start. The program does not confirm them`
  return p.on ? "Waiting for the next contact" : "Off"
}

/** Whether N1MM is heard. It tells the radio at least every 10 seconds, when that is switched on there. */
export function contestLogNote(v: ContestLogView, now: number): string {
  if (!v.on) return "Off"
  if (v.problem) return v.problem
  if (!v.heardMs) return "Listening. Nothing heard yet"
  const ago = Math.max(0, Math.round((now - v.heardMs) / 1000))
  const when = ago < 60 ? `${ago} s ago` : ago < 3600 ? `${Math.floor(ago / 60)} min ago` : "over an hour ago"
  return `Heard${v.station ? ` ${v.station}` : ""} ${when} · ${v.contacts} ${v.contacts === 1 ? "contact" : "contacts"} stored or corrected`
}
