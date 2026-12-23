// Words for the Sync settings. The logbook keeps the switches and the queue;
// nothing here uploads.

import type { ServiceTarget, SyncTarget, TargetView, Unsent } from "./api.ts"

/** What each service calls its secret, and where the operator finds it. */
export const SERVICES: Record<ServiceTarget, { secret: string; where: string; checks: boolean }> = {
  qrz: { secret: "Logbook API key", where: "On QRZ, in your logbook's settings. Needs a QRZ subscription. A key is for one logbook, which has one call.", checks: true },
  club_log: { secret: "API token", where: "On Club Log, in Settings, API. Create a token for this app, not in test mode.", checks: true },
  eqsl: { secret: "Password", where: "Your eQSL password. The QTH nickname is only for several accounts with one call.", checks: false },
  hrdlog: { secret: "Upload code", where: "From the email HRDLOG.net sent when you registered. It is not your password.", checks: false },
}

export const isService = (target: SyncTarget): target is ServiceTarget => target in SERVICES

/** The upload targets, in the order the settings show them, with what each takes. */
export const SYNC_TARGETS: readonly (readonly [SyncTarget, string, string])[] = [
  ["lotw", "LoTW", "every contact"],
  ["qrz", "QRZ Logbook", "every contact"],
  ["club_log", "Club Log", "every contact"],
  ["eqsl", "eQSL", "every contact"],
  ["hrdlog", "HRDLOG.net", "every contact"],
  ["pota", "POTA", "park activations"],
]

const counted = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`

/** `2 waiting · 5 sent · 1 failed · 1 conflict`, or `Nothing queued`. */
export function queueLine(t: TargetView): string {
  const parts = [
    t.waiting ? `${t.waiting} waiting` : null,
    t.sent ? `${t.sent} sent` : null,
    t.failed ? `${t.failed} failed` : null,
    t.conflicts ? counted(t.conflicts, "conflict") : null,
  ].filter(Boolean)
  return parts.length ? parts.join(" · ") : "Nothing queued"
}

/** What queueing earlier contacts did. */
export function queuedNote(name: string, queued: number): string {
  return queued ? `Queued ${counted(queued, "contact")} for ${name}` : `Every contact ${name} takes is already queued or sent`
}

/** Whether contacts can be sent to it from here, and so also by themselves. */
export const sendable = (target: SyncTarget) => target === "lotw" || isService(target)

/** `K1ABC 2026-12-20 1944 20M CW`, and as whom, when that is somebody else. */
export function unsentLine(u: Unsent, own: string): string {
  const date = u.date.replace(/^(\d{4})(\d\d)(\d\d)$/, "$1-$2-$3")
  const as = u.station && u.station.toUpperCase() !== own.toUpperCase() ? `as ${u.station}` : ""
  return [u.call, date, u.time, u.band, u.mode, as].filter(Boolean).join(" ")
}
