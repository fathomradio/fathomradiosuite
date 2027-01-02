import type { ContestLogView, OtherProgram, ProgramView, RadioHolderSettings, RadioHolderView } from "./api.ts"

export const FORMS = [
  ["adif", "ADIF text"],
  ["wsjtx", "As WSJT-X does"],
  ["dxkeeper", "To DXKeeper (TCP 52001)"],
  ["n3fjp", "To N3FJP (TCP 1100)"],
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
  if (p.sent) return `${p.sent} sent since the start. The program does not confirm that it kept them`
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

export const HOLDERS = [
  ["n3fjp", "N3FJP program", "127.0.0.1:1100"],
  ["commander", "DXLab Commander", "127.0.0.1:52002"],
] as const satisfies readonly (readonly [RadioHolderSettings["kind"], string, string])[]

/** `Connected to Example Log · 14.025 MHz · 2 contacts stored`. */
export function holderNote(v: RadioHolderView): string {
  if (!v.on) return "Off"
  if (v.problem) return v.problem
  if (!v.connected) return "Connecting…"
  const stored = v.stored ? `${v.stored} ${v.stored === 1 ? "contact" : "contacts"} stored` : ""
  return [`Connected${v.program ? ` to ${v.program}` : ""}`, v.freqHz ? `${v.freqHz / 1e6} MHz` : "no radio there", stored].filter(Boolean).join(" · ")
}
