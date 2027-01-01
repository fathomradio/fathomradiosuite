// Downloads made by the local app, `fathomsatellite app`. The page itself
// never asks another site. No DOM here.
import type { RadioChoices, StationIdentity, UpdateView } from "@fathom/ui"
import type { RecordingEntry } from "@fathom/ui/recordings"
import type { Contact, Follow, WantedPass } from "./follow.ts"
import type { Source } from "./sources.ts"
import type { Transmitter } from "./transmitters.ts"

export interface Feed {
  id: string
  name: string
  from: string
  holds: "elements" | "fallback" | "transmitters"
  on: boolean
  credit: string
  login: boolean
  own: boolean
  /** A file on this computer that is read again when it changes. */
  local: boolean
  busy: boolean
  /** Seconds until it may be asked for again. */
  wait: number
  good: number | null
  count: number
  skipped: number
  error: string | null
  halted: boolean
  version: number
}
export interface Status {
  daily: boolean
  /** The local app asks no site for anything. */
  offline: boolean
  /** Where the local app keeps its downloads and settings. */
  folder: string
  feeds: Feed[]
  /** Where announcements are also sent, and how the last one went. */
  push: { site: string | null; sent: { good: number | null; error: string | null } }
  /** A newer version of this app that is out, if one is known. */
  newer: string | null
  /** The pass that the station's equipment follows. */
  follow: Follow
}

export type Login = { password: { user: string; password: string } } | { token: { token: string } }
export type Ask =
  | { do: "daily"; on: boolean }
  | { do: "offline"; on: boolean }
  | { do: "switch"; id: string; on: boolean }
  | { do: "refresh"; id: string | null }
  | { do: "add"; feed: { name: string; url: string; login: Login | null } }
  | { do: "remove"; id: string }
  | { do: "push"; to: { url: string; login: Login | null } | null }
  /** `again` sends words that were sent a moment ago. */
  | { do: "say"; text: string; again: boolean }
  | { do: "follow"; pass: WantedPass }
  | { do: "stopFollowing" }
  /** Back to the chosen downlink, with the uplink set for it now. */
  | { do: "recenter" }
  | { do: "log"; contact: Contact }
  /** Null is the usual station. */
  | { do: "chooseRadio"; name: string | null }
  /** Takes it off the list that the suite's apps share. The file stays. */
  | { do: "forgetRecording"; id: string }
  /** Shows that folder in the file manager. */
  | { do: "showFolder" }

/** What a recording can come from, and where it goes. */
export interface Inputs { inputs: { id: string; label: string }[]; error: string | null; stream: string; folder: string }
export const inputs = async (get: typeof fetch = fetch) => await answered(await get("data/inputs")) as Inputs

/** What the suite's apps recorded on this computer. */
export const recordings = async (get: typeof fetch = fetch) => await answered(await get("data/recordings")) as RecordingEntry[]
export const forgetRecording = (id: string) => ask({ do: "forgetRecording", id })

/** What the operator wrote on the station panel. Null without a station. */
export const stationIdentity = async (get: typeof fetch = fetch) => await answered(await get("data/identity")) as StationIdentity | null

/** The radios of this computer, and the one in use. */
export const radios = async (get: typeof fetch = fetch) => await answered(await get("data/radios")) as RadioChoices
export const chooseRadio = async (name: string | null) => { await ask({ do: "chooseRadio", name }) }

type AskVersions = { do: "check" } | { do: "set"; on: boolean; test: boolean } | { do: "skip"; version: string }
const askVersions = async (what: AskVersions) => await answered(await fetch("data/versions", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(what) })) as UpdateView

/** Newer versions of this app. The local app asks for them, not the page. */
export const versions = {
  look: async () => await answered(await fetch("data/versions")) as UpdateView,
  check: () => askVersions({ do: "check" }),
  set: (on: boolean, test: boolean) => askVersions({ do: "set", on, test }),
  skip: (version: string) => askVersions({ do: "skip", version }),
  open: async (page: string) => { window.open(page, "_blank", "noopener,noreferrer") },
}

/** A kept file, and which one it is. */
export interface Kept { version: number; good: number; text: string }

const answered = async (reply: Response): Promise<unknown> => {
  if (!reply.headers.get("content-type")?.startsWith("application/json")) throw new Error("not the local app")
  const v = await reply.json() as unknown
  if (!reply.ok) throw new Error((v as { error?: string }).error ?? "FathomSatellite could not do this")
  return v
}

/** What the local app says. Null when this page is not served by it. */
export async function status(get: typeof fetch = fetch): Promise<Status | null> {
  const reply = await get("data/status")
  if (!reply.headers.get("content-type")?.startsWith("application/json")) return null
  return await answered(reply) as Status
}

/** Ask the local app for something. Throws with its reason when it does not. */
export async function ask(what: Ask, get: typeof fetch = fetch): Promise<Status> {
  return await answered(await get("data/do", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(what) })) as Status
}

/** The files of `now`, reading only those that changed. The same map when none did. */
export async function files(now: Pick<Status, "feeds">, old: ReadonlyMap<string, Kept>, get: typeof fetch = fetch): Promise<ReadonlyMap<string, Kept>> {
  const next = new Map<string, Kept>()
  let changed = false
  for (const f of now.feeds) {
    const have = old.get(f.id)
    if (f.good === null) continue
    if (have?.version === f.version) {
      next.set(f.id, have)
      continue
    }
    const reply = await get(`data/file/${encodeURIComponent(f.id)}`)
    if (reply.ok) {
      next.set(f.id, { version: f.version, good: f.good, text: await reply.text() })
      changed = true
    } else if (have) next.set(f.id, have)
  }
  return changed || next.size !== old.size ? next : old
}

/** The name of a feed among the operator's own sources, which keep theirs. */
export const feedName = (feed: Pick<Feed, "name">, own: readonly Source[]) => own.some(s => s.name === feed.name) ? `${feed.name} (downloaded)` : feed.name

/** Satellites worth taking from the fallback list, which has very many others. */
export const fallbackIds = (all: readonly Transmitter[]) => [...new Set(all.filter(t => t.amateur).map(t => t.satellite))]

/** `5 min`, `3 h`, `2 days`. */
export function ago(seconds: number): string {
  const s = Math.max(0, seconds)
  if (s < 90) return "a moment"
  if (s < 5400) return `${Math.round(s / 60)} min`
  return s < 172800 ? `${Math.round(s / 3600)} h` : `${Math.round(s / 86400)} days`
}

/** How a feed stands, in one or two short sentences. */
export function standing(feed: Feed, now: number): string {
  const what = `${feed.holds === "transmitters" ? "transmitter" : "satellite"}${feed.count === 1 ? "" : "s"}`
  const have = feed.good === null ? (feed.local ? "Nothing loaded yet" : "Not downloaded yet")
    : `${feed.count} ${what}, ${feed.local ? "loaded" : "up to date"} ${ago(now - feed.good)} ago${feed.skipped ? `, ${feed.skipped} skipped` : ""}`
  if (feed.busy) return `${have}. Downloading`
  return feed.wait > 0 ? `${have}. Can be refreshed in ${ago(feed.wait)}` : have
}
