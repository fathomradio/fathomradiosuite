// Sharing the log with other field computers, through a folder or over a
// private network. The logbook does the exchange; this keeps the settings and
// words the result.

import type { Activation } from "./activations.ts"
import type { LiveSetup, LiveView, PassedSpot, ShareSetup, ShareView } from "./api.ts"
import type { SpotRow } from "./bus.ts"
import { bandOf } from "./bandmap.ts"
import { formatFrequency } from "./entry.ts"

const SHARE_KEY = "fathomlogger.field.share"
/** Seconds between exchanges while sharing is on. */
export const SHARE_EVERY = 30

/** Seconds between looks at live sharing, which goes on by itself. */
export const LIVE_EVERY = 2

/** A shared folder, or a network: as coordinator, joined to one, or without any. */
export type ShareWay = "folder" | "lead" | "join" | "direct"
export const SHARE_WAYS: readonly (readonly [ShareWay, string])[] = [
  ["folder", "Shared folder or memory stick"],
  ["lead", "Network: this computer coordinates"],
  ["join", "Network: join a coordinator"],
  ["direct", "Network: every computer with every other"],
]

export type Share = {
  on: boolean
  way: ShareWay
  /** The private address this computer listens at. */
  address: string
  /** The ways in which this computer sent a code, and may go on with that log. */
  joined: readonly ShareWay[]
  folder: string | null
  label: string
  /** Made up once, so this computer keeps one file in the folder. */
  device: string
  /** UTC, `2026-12-17T12:00`. Contacts made earlier stay private. */
  since: string
}

const newDevice = () => [...crypto.getRandomValues(new Uint8Array(8))].map((b) => b.toString(16).padStart(2, "0")).join("")

export function readShare(store: Pick<Storage, "getItem" | "setItem">, now = new Date()): Share {
  let saved: Partial<Share> | null = null
  try {
    saved = JSON.parse(store.getItem(SHARE_KEY) ?? "null")
  } catch {
    // Start again below.
  }
  const text = (v: unknown) => (typeof v === "string" ? v : "")
  const known = /^[0-9a-f]{16}$/.test(text(saved?.device))
  const share: Share = {
    on: saved?.on === true,
    way: SHARE_WAYS.find(([way]) => way === saved?.way)?.[0] ?? "folder",
    address: text(saved?.address),
    joined: SHARE_WAYS.map(([way]) => way).filter((way) => Array.isArray(saved?.joined) && saved.joined.includes(way)),
    folder: text(saved?.folder) || null,
    label: text(saved?.label),
    device: known ? saved!.device! : newDevice(),
    since: /^\d{4}-\d\d-\d\dT\d\d:\d\d$/.test(text(saved?.since)) ? saved!.since! : `${now.toISOString().slice(0, 10)}T00:00`,
  }
  if (!known) saveShare(store, share)
  return share
}

export function saveShare(store: Pick<Storage, "setItem">, share: Share): void {
  store.setItem(SHARE_KEY, JSON.stringify(share))
}

/** Why sharing cannot be turned on yet, or null. */
export function shareProblem(share: Share, keyFile: string | null): string | null {
  if (share.way === "join") return isJoined(share) ? null : "Join a coordinator first"
  if (!keyFile && !keyComes(share)) return "Choose the activation key, or make one"
  if (share.way === "folder" && !share.folder) return "Choose the shared folder"
  if (share.way !== "folder" && !share.address.trim()) return "Type this computer's address on the private network"
  if (!/^[A-Za-z0-9 -]{1,24}$/.test(share.label.trim())) return "Name this computer with up to 24 letters, digits, spaces or dashes"
  return null
}

/** The activation key comes from another computer, so none is chosen here. */
export function keyComes(share: Share): boolean {
  return share.way === "join" || (share.way === "direct" && isJoined(share))
}

export function isJoined(share: Share): boolean {
  return share.joined.includes(share.way)
}

/** `share` turned on after a code was taken, or off after leaving. */
export function withJoined(share: Share, joined: boolean): Share {
  const others = share.joined.filter((way) => way !== share.way)
  return { ...share, on: joined, joined: joined ? [...others, share.way] : others }
}

/** What live sharing needs, or null when it is off, incomplete or by folder. */
export function liveSetup(share: Share, keyFile: string | null): LiveSetup | null {
  if (!share.on || share.way === "folder" || shareProblem(share, keyFile)) return null
  return { way: share.way, keyFile: keyComes(share) ? null : keyFile, address: share.address.trim(), label: share.label.trim(), since: share.since }
}

/** What the logbook needs, or null while something is missing. */
export function shareSetup(share: Share, keyFile: string | null): ShareSetup | null {
  if (share.way !== "folder" || shareProblem(share, keyFile)) return null
  return { keyFile: keyFile!, folder: share.folder!, label: share.label.trim(), device: share.device, since: share.since }
}

const contacts = (n: number) => `${n} ${n === 1 ? "contact" : "contacts"}`

/** Where the shared contacts are. A copy counts once another computer has shown that it holds it. */
export function copiesLine(view: ShareView): string {
  if (!view.shared) return "No contacts to share yet."
  if (!view.computers.length) return `${contacts(view.shared)} shared. No other computer has used this folder yet, so they are only here.`
  if (!view.onlyHere) return `${contacts(view.shared)} shared, each on at least two computers.`
  return `${contacts(view.shared)} shared. ${contacts(view.onlyHere)} ${view.onlyHere === 1 ? "is" : "are"} only on this computer until another one takes ${view.onlyHere === 1 ? "it" : "them"}.`
}

export function computerLine({ name, behind }: ShareView["computers"][number]): string {
  return behind ? `${name}: ${contacts(behind)} behind when it last wrote` : `${name}: has everything here`
}

/** What the last exchange means for the button in the top bar. */
export function shareBadge(on: boolean, view: ShareView | null, problem: string | null): string {
  if (!on) return ""
  if (problem) return "not reached"
  if (!view) return ""
  if (view.conflicts) return `${view.conflicts} to settle`
  return view.onlyHere ? `${view.onlyHere} only here` : "all copied"
}

const ago = (seconds: number) => (seconds < 15 ? "here now" : seconds < 90 ? `last heard ${seconds} s ago` : `last heard ${Math.round(seconds / 60)} min ago`)

/** How this computer stands with the others on the network. */
export function liveLine(view: LiveView): string {
  const lead = view.lead || view.address
  switch (view.state) {
    case "open":
      return `Listening at ${view.address}`
    case "closed":
      return "Closed. Turn sharing off and on to open it again"
    case "waiting":
      return `Waiting for the operator at ${view.address} to accept this computer`
    case "joining":
      return `Comparing with ${lead}`
    case "together":
      return `Together with ${lead}`
    case "behind":
      return `Not yet the same as ${lead}`
    case "lost":
      return `${lead} does not answer. Trying again every few seconds`
    case "removed":
      return "No longer in this log. Leave it, then join with a new code"
  }
}

/** Where the contacts are. Only contacts another computer stored count as copied. */
export function liveCopies(view: LiveView): string {
  if (!view.shared) return "No contacts to share yet."
  if (view.verified) return `${contacts(view.shared)}, checked to be the same on all ${view.computers.length + 1} computers.`
  if (!view.onlyHere) return `${contacts(view.shared)} shared, each on at least two computers.`
  return `${contacts(view.shared)} shared. ${contacts(view.onlyHere)} not confirmed on another computer yet.`
}

export function liveComputer({ name, behind, heard, own }: LiveView["computers"][number]): string {
  if (own) return `${name} (this computer)`
  const stands = behind === null ? "not compared yet" : behind ? `${contacts(behind)} behind` : "has everything"
  return `${name}: ${stands}, ${heard === null ? "not heard from yet" : ago(heard)}`
}

/** Whom a spot can be handed to: computers that are here now. Null is the coordinator. */
export function othersHere(view: LiveView | null): { id: string | null; name: string }[] {
  if (!view) return []
  const joined = view.state === "together" || view.state === "behind"
  if (!joined && view.state !== "open") return []
  const here = view.computers.filter((c) => !c.own && c.heard !== null && c.heard < 15).map(({ id, name }) => ({ id, name }))
  return joined ? [{ id: null, name: view.lead || "the coordinator" }, ...here] : here
}

/** What another operator needs to work this spot. */
export function toPass(spot: SpotRow): PassedSpot {
  return {
    call: spot.call,
    freqHz: spot.freqHz,
    mode: spot.mode,
    grid: spot.grid ?? null,
    places: spot.activations.flatMap((a) => (a.reference ? [{ program: a.program, reference: a.reference }] : [])).slice(0, 5),
    comment: [...spot.comment.replace(/\p{Cc}/gu, " ")].slice(0, 80).join(""),
  }
}

/** A spot that was handed over, as one to draft or tune to. */
export function fromPassed({ from, spot }: LiveView["passed"][number]): SpotRow {
  const activations = spot.places.flatMap(({ program, reference }): Activation[] =>
    program === "POTA" || program === "SOTA" || program === "WWFF" ? [{ program, reference, name: null, status: "unknown" }] : [])
  return {
    call: spot.call, freqHz: spot.freqHz, mode: spot.mode, grid: spot.grid, comment: spot.comment, activations,
    mhz: formatFrequency(spot.freqHz), band: bandOf(spot.freqHz), sources: [], reporter: from, heardMs: Date.now(), dupe: false, needs: [],
  }
}

export function passedLine({ from, spot }: LiveView["passed"][number]): string {
  const places = spot.places.map((p) => ` at ${p.program} ${p.reference}`).join("")
  return `${from} passes you ${spot.call} on ${formatFrequency(spot.freqHz)}${spot.mode && ` ${spot.mode}`}${places}`
}

export function liveBadge(on: boolean, view: LiveView | null, problem: string | null): string {
  if (!on) return ""
  if (problem) return "not shared"
  if (!view) return ""
  if (view.state === "closed" || view.state === "removed") return "not shared"
  if (view.asking.length) return `${view.asking.length} ${view.asking.length === 1 ? "asks" : "ask"} to join`
  if (view.state === "waiting") return "waiting"
  if (view.state === "lost") return view.onlyHere ? `not reached, ${view.onlyHere} only here` : "not reached"
  if (view.conflicts) return `${view.conflicts} to settle`
  if (view.onlyHere) return `${view.onlyHere} only here`
  return view.computers.length || view.state !== "open" ? "all copied" : "nobody joined"
}

/** `ABCD-2345`, easier to read aloud. */
export function spokenCode(code: string): string {
  return code.length === 8 ? `${code.slice(0, 4)}-${code.slice(4)}` : code
}
