// Which satellites can be heard or worked soon with the operator's radio. No DOM and no clock here.
import type { Pass } from "./passes.ts"
import { overlaps, parseRanges, type Band, type Transmitter, type Wish } from "./transmitters.ts"

/** Rising within this long counts as soon. */
export const SOON_S = 3600
/** One that is up must stay up for this long. */
export const LEFT_S = 300

export type Reach = "work" | "hear" | "none" | "unknown"

/**
 * What the radio can do with a satellite. To work it, one of its transmitters
 * must be heard and its uplink must be in the ranges for sending.
 */
export function reach(list: readonly Transmitter[] | undefined, receive: readonly Band[], send: readonly Band[]): Reach {
  const down = (list ?? []).filter(t => t.downlink)
  if (!down.length || !receive.length) return "unknown"
  const heard = down.filter(t => overlaps(t.downlink, receive))
  if (heard.some(t => overlaps(t.uplink, send))) return "work"
  return heard.length ? "hear" : "none"
}

export interface Candidate { pass: Pass; reach: Reach }

/** Passes that begin within the hour or last five minutes more, by what the radio can do. */
export function candidates(passes: readonly Pass[], now: number, sent: ReadonlyMap<number, readonly Transmitter[]>, wish: Wish): Candidate[] {
  const receive = parseRanges(wish.receive) ?? []
  const send = parseRanges(wish.transmit) ?? []
  return passes
    .filter(p => p.start > now ? p.start <= now + SOON_S : p.end >= now + LEFT_S)
    .map(pass => ({ pass, reach: reach(sent.get(pass.satellite), receive, send) }))
}

/** Why the two groups may leave something out. */
export function incomplete(list: readonly Candidate[], wish: Wish): string[] {
  const why: string[] = []
  const receive = parseRanges(wish.receive)
  const send = parseRanges(wish.transmit)
  if (!receive?.length) why.push(receive ? "Enter the range of your receiver under Filters to sort these." : "The range of your receiver is not valid.")
  if (!send?.length) why.push(send ? "Enter the range of your transmitter under Filters to see which you can work." : "The range of your transmitter is not valid.")
  if (receive?.length) {
    const unknown = list.filter(c => c.reach === "unknown").length
    if (unknown) why.push(`${unknown === 1 ? "One satellite has" : `${unknown} satellites have`} no published downlink.`)
  }
  return why
}
