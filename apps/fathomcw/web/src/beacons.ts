// The beacons of the NCDXF/IARU International Beacon Project, and following
// one of them from band to band. The order, the frequencies and the turns are
// those published on ncdxf.org. The clock of the computer decides whose turn
// it is, and a beacon may be off the air.

/** In the order in which they send, each with its place. */
export const BEACONS: Readonly<Record<string, string>> = {
  "4U1UN": "United Nations, New York", VE8AT: "Canada", W6WX: "United States", KH6RS: "Hawaii", ZL6B: "New Zealand",
  VK6RBP: "Australia", JA2IGY: "Japan", RR9O: "Russia", VR2B: "Hong Kong", "4S7B": "Sri Lanka", ZS6DN: "South Africa",
  "5Z4B": "Kenya", "4X6TU": "Israel", OH2B: "Finland", CS3B: "Madeira", LU4AA: "Argentina", OA4B: "Peru", YV5B: "Venezuela",
}
export const BEACON_CALLS = Object.keys(BEACONS)

/** They share these. Each sends in CW at 22 words a minute, in turn. */
export const NCDXF = [14_100, 18_110, 21_150, 24_930, 28_200]

export const TURN_MS = 10_000
/** The radio changes band this long before a turn, so that it has settled. */
const EARLY_MS = 1_000

/** Who sends on `khz` at `now`, or nothing when no beacon uses it. */
export function beaconOn(khz: number, now: number): string | undefined {
  const band = NCDXF.findIndex((f) => Math.abs(f - khz) < 0.5)
  if (band < 0) return undefined
  const n = BEACON_CALLS.length
  return BEACON_CALLS[(((Math.floor(now / TURN_MS) - band) % n) + n) % n]
}

/** Where to be for `call` now. Between its rounds that is its first band. */
export function beaconKhz(call: string, now: number): number {
  return NCDXF.find((khz) => beaconOn(khz, now + EARLY_MS) === call) ?? NCDXF[0]
}

/** Milliseconds to the next change of band. */
export const nextTurnIn = (now: number): number => TURN_MS - ((now + EARLY_MS) % TURN_MS)

export type FollowView = {
  /** Where following last put the radio, kHz. Nothing before the first time. */
  put: number | null
  /** Where the radio is now, kHz. */
  at: number | null
  /** There is a radio that can be moved. */
  radio: boolean
  /** The window for sending is open. */
  sending: boolean
}

/** Why following has to end, or nothing. The operator's own tuning always wins. */
export function whyStop(view: FollowView): string {
  if (view.sending) return "Stopped tuning to the beacon: the transmit panel is open."
  if (!view.radio) return "Stopped tuning to the beacon: there is no radio to tune."
  if (view.put !== null && (view.at === null || Math.abs(view.at - view.put) > 0.5)) return "Stopped tuning to the beacon: the radio was tuned elsewhere."
  return ""
}
