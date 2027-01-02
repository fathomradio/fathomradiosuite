// A contact to review in a logger, as an ADIF file. It has the frequency that
// was listened on, never the centre of the capture. Nothing is logged here.

import type { Mode } from "./recording.ts"

/** ADIF's name for each mode. A broadcast station is no contact. */
const ADIF: Partial<Record<Mode, readonly [mode: string, submode?: string]>> = {
  am: ["AM"], fm: ["FM"], usb: ["SSB", "USB"], lsb: ["SSB", "LSB"], cw: ["CW"],
}
export const canLog = (mode: Mode) => mode in ADIF

export interface Draft {
  call: string
  hz: number
  mode: Mode
  /** `2026-01-01 00:00`, in UTC. */
  utc: string
  report: string
  note: string
}

/** Why there is no file yet, or null. */
export function whyNot(d: Draft): string | null {
  if (!/^[A-Z0-9/]{3,20}$/.test(d.call) || !/\d/.test(d.call)) return "Enter the callsign of the station."
  const at = Date.parse(`${d.utc.replace(" ", "T")}:00Z`)
  if (!/^\d{4}-\d\d-\d\d \d\d:\d\d$/.test(d.utc) || Number.isNaN(at)) return "Enter the date and time in UTC, such as 2026-01-31 18:05."
  return canLog(d.mode) ? null : "Broadcast stations cannot be logged as a contact."
}

/** ADIF counts characters and takes plain ASCII. */
const plain = (text: string) => text.normalize("NFKD").replace(/[^\x20-\x7e]/g, "").trim()
const field = (name: string, text: string) => (text ? `<${name}:${text.length}>${text} ` : "")

export function adif(d: Draft): string {
  const [mode, submode = ""] = ADIF[d.mode]!
  const record = [
    field("CALL", d.call), field("QSO_DATE", d.utc.slice(0, 10).replaceAll("-", "")), field("TIME_ON", d.utc.slice(11).replace(":", "")),
    field("FREQ", (d.hz / 1e6).toFixed(6)), field("MODE", mode), field("SUBMODE", submode), field("RST_SENT", plain(d.report)), field("COMMENT", plain(d.note)),
  ].join("")
  return `FathomSDR\n${field("ADIF_VER", "3.1.4")}${field("PROGRAMID", "FathomSDR")}<EOH>\n${record}<EOR>\n`
}
