// What the page shows from the station bus: the connected apps in the top bar,
// the radio's dial, and the spot pane. The shell keeps the link; these are
// the small rules the page applies to what it reports.

import type { Member } from "./api.ts"
import type { Activation } from "./activations.ts"
import { hasEntry, type EntryFields } from "./entry.ts"

export type RigView = { freqHz: number; mode: string; stale: boolean }

/** One message a decoder program read. */
export type Decode = {
  id: string
  /** When its period began. */
  utcMs: number
  program: string
  message: string
  mode: string
  freqHz: number
  band: string | null
  /** Above the dial, when that is known. */
  audioHz: number | null
  snr: number
  dtMs: number
  /** Who sent it, to whom, and the grid in it. Empty when it has none. */
  call: string
  to: string
  grid: string
  powerDbm: number | null
  doubtful: boolean
  playback: boolean
}

/** What a decoder program is doing. */
export type Decoder = {
  program: string
  dialHz: number
  mode: string
  myCall: string
  /** The station it is set to call, or empty. */
  dxCall: string
  txEnabled: boolean
  transmitting: boolean
  txMessage: string
  periodS: number
}

/** The least sure first. */
export const TRUST = ["doubtful", "single", "likely", "sure"] as const
export type Trust = (typeof TRUST)[number]

export type SpotRow = {
  /** The last message a decoder program read from it. */
  decode?: Decode
  /** `working` when a decoder is set to it, or `calling you`. */
  exchange?: "working" | "calling you"
  /** The last report it gave the operator. */
  gave?: { db: string; atMs: number }
  /** Seconds in a period of the decoder that heard it, or 0. */
  periodS?: number
  grid?: string | null
  /** With no grid of its own, the one this station gave when it was last worked. Only for the map. */
  logGrid?: string | null
  /** With neither, the one a callsign lookup gave for its home. Only for the map. */
  lookupGrid?: string | null
  call: string
  freqHz: number
  mhz: string
  band: string | null
  mode: string
  sources: string[]
  /** When each source last reported it. */
  ages?: Record<string, number>
  /** How many stations reported it, and how sure that makes it. */
  reporters?: number
  trust?: Trust
  /** Cluster spotters of the last 10 minutes. Skimmers are not people. */
  people?: number
  /** A better reported call on the frequency that this may be a wrong copy of. */
  maybe?: string | null
  /** Where it was before on this band and mode, or where it went, in MHz. */
  movedFrom?: string | null
  movedTo?: string | null
  reporter: string
  comment: string
  heardMs: number
  dupe: boolean
  /** What working it would add that the log lacks, such as "new grid". */
  needs: string[]
  /** The log has a contact with this call. */
  known?: boolean
  /** From the operator's country file. */
  entity?: string | null
  continent?: string | null
  /** The entity's DXCC number, from a file that has them. */
  dxcc?: number | null
  cqZone?: number | null
  ituZone?: number | null
  /** The prefix that counts for WPX. */
  prefix?: string | null
  /** The US state it is in, when a spot said so. */
  state?: string | null
  /** The state of its home address, and the counties that could be in, such as `MA,Hampden`. */
  homeState?: string | null
  counties?: string[]
  reporterContinent?: string | null
  reporterZone?: number | null
  /** What the public lists say of the call. */
  member?: Member
  /** Parks it announced for now, without having said it is there. */
  announced?: string[]
  /** The parks and summit the station says it is at. */
  activations: Activation[]
}

/** What one receiver, such as FathomSDR, hears of the listed stations. A station that is not in it was not listened to. */
export type EarReport = { client: string; name: string; signals: { freqHz: number; mode: string; /** dB over the noise, or null without a signal. */ snr: number | null }[] }

/** A radio beside the one that the logger uses. `follows` is the one whose dial it follows now. */
export type OtherRadio = { name: string; freqHz: number; mode: string; answers: boolean; transmits: boolean; follows: string | null; /** Its station relays function-key messages. */ messages?: boolean }

/** One connection. `posts` is where the operator's own spots go. */
export type ClusterLink = { session: number; label: string; kind: "cluster" | "rbn"; posts: boolean }

export type BusView = {
  connected: boolean
  peers: string[]
  owner: string | null
  rig: RigView | null
  /** The other radios on this computer whose stations run. */
  radios?: OtherRadio[]
  /** Somebody stopped the station from an app or a phone. */
  stopped?: { by: string; atMs: number } | null
  /** Receivers that listen at many of the listed stations at once. */
  receivers?: EarReport[]
  /** The radio as a contest logger tells it, used while there is no other. */
  contestRig?: RigView | null
  /** Another program that holds the radio, when the operator follows one. */
  holder?: Holder | null
  /** The radio as that program tells it. */
  heldRig?: RigView | null
  /** The dial of the decoder program that is followed. */
  decoderRig?: RigView | null
  /** The station can fill in a decoder program (API 1.12). */
  fills?: boolean
  clusterSession: number
  /** The cluster that the operator's own spots go to. */
  cluster: string | null
  /** Every cluster and skimmer feed that is connected. */
  clusters?: ClusterLink[]
  spotsOn: boolean
  decoders?: Decoder[]
  /** Stations at parks come from the park site. */
  parksOn?: boolean
  /** Stations in WWFF areas come from the WWFF site. */
  floraOn?: boolean
  /** Heard stations are kept beside the log. Off by default. */
  historyOn: boolean
  /** Why the last heard station could not be kept. */
  historyProblem: string | null
  spots: SpotRow[]
  /** The station relays function-key messages (API 1.7). */
  messages: boolean
  /** What became of the message this logger asked for last (API 1.35). */
  message?: { requestId: string; phase: MessagePhase; note: string; /** What really goes out, when the sender tells (API 1.44). */ text?: string } | null
  /** The program that sends the operator's voice, while there is one (API 1.13). */
  voice?: VoiceSender | null
  /** Contacts picked in another app, oldest first, waiting for review. Not in the log. */
  drafts: DraftRow[]
  /** Names of satellites another app says are up now. */
  overhead?: string[]
  /** The station's clock against its reference, to a tenth of a second. */
  clock?: { source: "gps" | "manual" | "system"; offsetMs: number | null; stale: boolean } | null
  /** Where the station's GPS receiver is, while it has a fix. */
  gpsGrid?: string | null
  /** The station picked last in another app of the suite. */
  picked?: Picked | null
}

export type Picked = { call: string; /** The app that says so. */ app: string; atMs: number }

/**
 * What a station picked in another app does here: its call goes into an entry
 * line that is empty or still holds the one before. Null leaves the line alone.
 */
export function followPick(line: EntryFields, picked: Picked, before: string): string | null {
  const own = line.call.trim().toUpperCase()
  return (own === "" || own === before) && own !== picked.call && !hasEntry({ ...line, call: "" }) ? picked.call : null
}

/** The GPS square, when the profile's grid is another one or empty. */
export function newGrid(gps: string | null | undefined, profile: string | null | undefined): string | null {
  if (!gps) return null
  const [a, b] = [gps.toUpperCase(), (profile ?? "").trim().toUpperCase()]
  return b && (a.startsWith(b) || b.startsWith(a)) ? null : gps
}

export type MessagePhase = "sending" | "sent" | "stopped" | "refused"

/** What the voice sender does. `sending` names the message on the air. */
export type VoiceSender = { sending: string; vox: "off" | "armed" | "open"; microphone: boolean; problem: string; /** Armed for holding a key, not for speaking. */ byHand: boolean; /** It can be armed that way. */ takesHand: boolean; /** It joins several recordings to one message. */ takesParts: boolean }

/** Another logging program whose radio is followed. */
export type Holder = { name: string; connected: boolean; radio: boolean; tune: boolean }

export type DraftRow = { id: string; spot: SpotRow; /** The contest exchanges, when the other app had them. */ exchangeSent?: string; exchangeRcvd?: string }

/** The drafts this page has not seen before. */
export function newDrafts(drafts: DraftRow[], seen: Set<string>): DraftRow[] {
  const fresh = drafts.filter((d) => !seen.has(d.id))
  for (const d of fresh) seen.add(d.id)
  return fresh
}

export const NO_BUS: BusView = { connected: false, cluster: null, clusterSession: 0, peers: [], owner: null, rig: null, spotsOn: false, historyOn: false, historyProblem: null, spots: [], messages: false, drafts: [] }

/** The names of the apps that can be at the station, in the order the top bar shows them. */
export const PEERS: { id: string; label: string }[] = [
  { id: "fathomcw", label: "FathomCW" },
  { id: "fathomdigital", label: "FathomDigital" },
  { id: "fathommodem", label: "FathomModem" },
  { id: "fathomsdr", label: "FathomSDR" },
  { id: "fathomsatellite", label: "FathomSatellite" },
  { id: "wsjt-x", label: "WSJT-X" },
]

/** An app at the station now. `owner` is the one that controls the radio. */
export type ConnectedApp = { label: string; owner: boolean }

/** The apps that are connected now: none without the station, and none that is not running. */
export function connectedApps(view: BusView): ConnectedApp[] {
  if (!view.connected) return []
  const here = PEERS.filter((p) => view.owner === p.id || view.peers.includes(p.id)).map((p) => ({ label: p.label, owner: view.owner === p.id }))
  // Decoders that report over UDP are no clients of the station. They come with their own name,
  // while a suite app's decodes carry its id, with the instance's name behind it when it has one.
  const ofSuite = (program: string) => PEERS.some((p) => program === p.id || program.startsWith(`${p.id} `))
  const heard = (view.decoders ?? []).map((d) => d.program).filter((program) => !ofSuite(program) && !here.some((a) => a.label === program))
  return [...here, ...heard.map((label) => ({ label, owner: false }))]
}

/** Words for a connected app, for its tooltip and screen readers. */
export const appWords = (app: ConnectedApp) => `${app.label}: connected${app.owner ? ", and controls the radio" : ""}`

/** The dial to fill the entry line from: a fresh reading of an open radio, else none. */
export function rigDial(view: BusView): { freqHz: number; mode: string } | null {
  const own = view.connected ? view.rig : null
  // The station's own radio, even one gone quiet, is never replaced by another.
  const rig = own ?? view.contestRig ?? view.heldRig ?? view.decoderRig
  if (!rig || rig.stale || rig.freqHz <= 0) return null
  return { freqHz: rig.freqHz, mode: rig.mode.trim().toUpperCase() }
}

/** The decoder program to follow: the one that transmits, then the last one that did while it runs. */
export function followedDecoder(decoders: Decoder[], was: string | null): string | null {
  const last = decoders.find((d) => d.program === was)
  if (last?.transmitting) return was
  return decoders.find((d) => d.transmitting)?.program ?? last?.program ?? null
}

/** The bus with a followed decoder first in its list, and its dial for when no radio is open. */
export function following(view: BusView, program: string | null): BusView {
  const d = view.decoders?.find((d) => d.program === program)
  if (!d || !view.decoders) return view
  const decoders = [d, ...view.decoders.filter((o) => o !== d)]
  return { ...view, decoders, decoderRig: d.dialHz > 0 ? { freqHz: d.dialHz, mode: d.mode, stale: false } : null }
}

const PHONE = ["PHONE", "SSB", "USB", "LSB", "AM", "FM", "WFM", "DIGITALVOICE"]

/** The group a mode counts in, or empty when it is not known. `CW-U` and `USB-D` are how some radios say it. */
export type ModeGroup = "CW" | "Phone" | "Digital"

export function modeGroup(mode: string): ModeGroup | "" {
  const name = mode.trim().toUpperCase()
  if (!name) return ""
  if (/^CW/.test(name)) return "CW"
  return PHONE.includes(name) ? "Phone" : "Digital"
}

/** Move the selected spot by `step`, staying in the list. -1 means none selected. */
export function moveSpot(selected: number, step: number, count: number): number {
  if (count === 0) return -1
  if (selected < 0) return step > 0 ? 0 : count - 1
  return Math.max(0, Math.min(count - 1, selected + step))
}

/** Keep keyboard selection on the same report through incoming spots and filters. */
export function spotKey(s: SpotRow) {
  return `${s.call}-${s.freqHz}-${s.heardMs}`
}
