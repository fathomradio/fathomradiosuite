// Public spots that were reviewed while no cluster was connected. Nothing here
// is sent by itself: the operator presses Send once a cluster is there.

export type WaitingSpot = { id: string; call: string; hz: number; note: string; at: number; until: number }

/** How long a spot may wait. A cluster gives it the time it arrives, so an old one would mislead. */
export const WAIT_MINUTES = [5, 10, 20, 30] as const
export const USUAL_WAIT = 10
const MOST = 20
const MINUTE = 60_000
const KEY = "fathomlogger.spots.waiting"

type Store = Pick<Storage, "getItem" | "setItem">

/** Those still worth sending. A clock that was set back does not keep one longer. */
export const stillWaiting = (list: WaitingSpot[], now: number): WaitingSpot[] =>
  list.filter((s) => now < s.until && now >= s.at - MINUTE)

/** Add a spot, or renew the one for the same call within 1 kHz. */
export function addWaiting(list: WaitingSpot[], spot: Pick<WaitingSpot, "call" | "hz" | "note">, minutes: number, now: number): WaitingSpot[] {
  const wait = WAIT_MINUTES.includes(minutes as 5) ? minutes : USUAL_WAIT
  const rest = stillWaiting(list, now).filter((s) => s.call !== spot.call || Math.abs(s.hz - spot.hz) > 1000)
  const next = { ...spot, id: `${spot.call}@${spot.hz}@${now}`, at: now, until: now + wait * MINUTE }
  return [...rest, next].slice(-MOST)
}

export function readWaiting(store: Store, now: number): WaitingSpot[] {
  try {
    const list: unknown = JSON.parse(store.getItem(KEY) ?? "[]")
    if (!Array.isArray(list)) return []
    const whole = list.filter((s): s is WaitingSpot => !!s && typeof s.id === "string" && typeof s.call === "string" && typeof s.note === "string" && [s.hz, s.at, s.until].every(Number.isFinite) && s.until - s.at <= 30 * MINUTE)
    return stillWaiting(whole, now).slice(-MOST)
  } catch {
    return []
  }
}

export const saveWaiting = (store: Store, list: WaitingSpot[]) => store.setItem(KEY, JSON.stringify(list))

/** `4 min ago, 6 min left` */
export function waitingNote(s: WaitingSpot, now: number): string {
  const ago = Math.max(0, Math.floor((now - s.at) / MINUTE))
  return `${ago ? `${ago} min ago` : "just now"}, ${Math.max(1, Math.ceil((s.until - now) / MINUTE))} min left`
}
