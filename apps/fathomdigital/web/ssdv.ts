// Pictures that come in packets.

import type { Heard } from "./api.ts"

export type Ssdv = Extract<Heard, { type: "ssdv" }> & { key: string }

const MOST = 20

/** Puts a picture in, or the fuller one in its place. The newest one is last. */
export function takeSsdv(all: Ssdv[], heard: Extract<Heard, { type: "ssdv" }>): Ssdv[] {
  // Numbers start over with the receiver, and times do not.
  const key = `${heard.started_ms}-${heard.number}`
  const at = all.findIndex((p) => p.key === key)
  return at < 0 ? [...all, { ...heard, key }].slice(-MOST) : all.map((p, n) => (n === at ? { ...heard, key } : p))
}

/** `N0CALL, picture 3, 320 by 240: 12 packets, 2 missing, the end did not come yet` */
export function ssdvText(p: Ssdv): string {
  const packets = `${p.packets} packet${p.packets === 1 ? "" : "s"}`
  const holes = p.missing ? `${p.missing} missing` : p.ended ? "complete" : ""
  return `${p.call}, picture ${p.picture}, ${p.width} by ${p.height}: ${[packets, holes, p.ended ? "" : "the end did not come yet"].filter(Boolean).join(", ")}`
}

export const ssdvName = (p: Ssdv) => `ssdv-${p.call.replace(/[^A-Z0-9]/g, "_")}-${p.picture}.jpg`
