// A live receiver, as `fathomsdr window` on this computer gives it. Its
// samples are numbered like those of a recording, only that the oldest go and
// new ones come. Opened in any other way, the page has no receiver.
import { LINES, passband, type Info, type Receiver, type View } from "./recording.ts"

export interface LiveState {
  /** Another one for each time the receiver was opened. */
  id: number
  name: string
  /** The samples there are. */
  first: number
  end: number
  /** SigMF, with every change of frequency and gain. */
  meta: string
  /** Why no more come. */
  ended: string | null
  tunes: boolean
  anyRate: boolean
}
export type Change = { centerHz: number } | { gainDb: number | null } | { rate: number }

/** What the receiver is doing. Null where there is none: the page was opened without one. */
export async function liveState(get: typeof fetch = fetch): Promise<LiveState | null> {
  const answer = await get("./live")
  if (!(answer.headers.get("content-type") ?? "").startsWith("application/json")) {
    if (answer.status === 409) throw Error(await answer.text())
    return null
  }
  return (await answer.json()) as LiveState
}

/** Where the engine reads samples from. Its threads need the whole address. */
export const samplesFrom = (id: number, page: string) => `${new URL("samples", page).href}?id=${id}`

/** Change the receiver and get what is so now. */
export async function changeReceiver(change: Change, post: typeof fetch = fetch): Promise<Record<string, number | null>> {
  const answer = await post("./change", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(change) })
  if (!answer.ok) throw Error(await answer.text())
  return (await answer.json()) as Record<string, number | null>
}

/** The last `lengthS` seconds, in whole lines, so that a line stays what it is while the picture moves. */
export function liveView(span: Pick<View, "low" | "high">, rate: number, end: number, lengthS: number): View {
  const step = lineStep(rate, lengthS)
  const to = Math.floor(end / step) * step
  return { low: span.low, high: span.high, from: to - LINES * step, to }
}
export const lineStep = (rate: number, lengthS: number) => Math.max(1, Math.round((lengthS * rate) / LINES))

/** The samples for the line that starts at `start`: as many as a picture of a recording takes, up to where the line ends. */
export function liveLineSamples(start: number, step: number, size: number): [number, number] {
  const to = start + step
  return [to - Math.max(size, Math.min(4 * size, step)), to]
}

/** Where the capture has to go so that `r` is heard, or null when it is inside. As `beside` in the core. */
export function moveFor(r: Pick<Receiver, "dialHz" | "widthHz" | "mode">, centerHz: number, rate: number): number | null {
  const [low, high] = passband(r)
  const edge = 0.45 * rate
  if (low >= centerHz - edge && high <= centerHz + edge) return null
  const off = rate / 4
  return r.widthHz < off && off + r.widthHz < edge ? r.dialHz + off : r.dialHz
}

/** The capture that runs now. */
export const newest = (info: Info) => info.segments.at(-1)!
