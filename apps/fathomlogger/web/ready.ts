// What to have on this computer before leaving for a place without a network.
// It only looks at what is here. Nothing is fetched, saved or sent.

import type { FilesView, ListKind, ListView, LiveView, Profile, StreetArea } from "./api.ts"
import type { BusView } from "./bus.ts"
import { listNote, LISTS } from "./lists.ts"

/** `ready` needs nothing, `look` is worth a look, `missing` will be missed, `extra` is only nice to have. */
export type Mark = "ready" | "look" | "missing" | "extra"
export type Item = { name: string; mark: Mark; says: string }

export type Here = {
  profile: Profile | null
  files: Pick<FilesView, "backup" | "backupProblem">
  lists: ListView[]
  countries: boolean
  live: Pick<LiveView, "state" | "computers"> | null
  bus: Pick<BusView, "connected" | "owner" | "rig" | "clock">
  /** Areas of the street map that are kept. */
  streets: StreetArea[]
  /** Contacts that services have not taken yet. */
  waiting: number
}

/** Lists older than this may lack new parks and calls. */
const OLD_MS = 30 * 86_400_000
/** FT8 and FT4 need the clock within about half a second. */
const CLOCK_MS = 500

const listOf = (here: Here, kind: ListKind, now: number, lacking: Mark): Item => {
  const list = here.lists.find((l) => l.kind === kind)
  if (!list?.rows) return { name: LISTS[kind].name, mark: lacking, says: "Not on this computer. Download it in Settings" }
  return { name: LISTS[kind].name, mark: now - list.fetchedMs > OLD_MS ? "look" : "ready", says: listNote(list, now) }
}

function station({ profile }: Here): Item {
  const name = "Station"
  if (!profile?.call) return { name, mark: "missing", says: "No callsign. Enter it in Settings" }
  const lacks = [!profile.grid && "grid", !profile.operator && "operator"].filter(Boolean)
  const from = profile.activity ? `, at ${profile.activity}` : ", at home"
  return lacks.length ? { name, mark: "look", says: `${profile.call}${from}. No ${lacks.join(" or ")}` } : { name, mark: "ready", says: `${profile.call} in ${profile.grid}${from}` }
}

function backup({ files }: Here): Item {
  const name = "Backup"
  if (!files.backup) return { name, mark: "missing", says: "Off. Turn it on under Log files, best on a USB stick" }
  if (files.backupProblem) return { name, mark: "missing", says: files.backupProblem }
  return { name, mark: "ready", says: `Each contact is also written to ${files.backup}` }
}

function clock({ bus }: Here): Item {
  const name = "Clock"
  const c = bus.clock
  if (!c || c.source === "system" || c.offsetMs === null) return { name, mark: "look", says: "Nothing to compare it with. A GPS receiver at the station can, without a network" }
  const off = `${(Math.abs(c.offsetMs) / 1000).toFixed(1)} s ${c.offsetMs > 0 ? "behind" : "ahead of"} ${c.source === "gps" ? "GPS" : "the time you set"}`
  if (c.stale) return { name, mark: "look", says: `Was ${off}. The reference has gone quiet` }
  return { name, mark: Math.abs(c.offsetMs) > CLOCK_MS ? "look" : "ready", says: Math.abs(c.offsetMs) < 50 ? "On time" : `${off[0]!.toUpperCase()}${off.slice(1)}` }
}

function radio({ bus }: Here): Item {
  const name = "Radio"
  if (!bus.connected || !bus.owner) return { name, mark: "extra", says: "None. Frequency and mode are typed" }
  if (!bus.rig || bus.rig.stale) return { name, mark: "look", says: "The radio is not responding" }
  return { name, mark: "ready", says: `Answers, ${bus.rig.mode || "no mode"}` }
}

function shared({ live }: Here): Item[] {
  const name = "Shared log"
  if (!live || live.state === "closed") return []
  const others = live.computers.filter((c) => !c.own)
  const late = others.filter((c) => c.behind !== 0)
  if (live.state === "lost" || live.state === "removed") return [{ name, mark: "look", says: "Not connected to the others" }]
  if (!others.length) return [{ name, mark: "look", says: "On, and no other computer has joined" }]
  return [late.length ? { name, mark: "look", says: `${late.map((c) => c.name).join(", ")} ${late.length === 1 ? "does" : "do"} not have every contact` } : { name, mark: "ready", says: `${others.length} other ${others.length === 1 ? "computer has" : "computers have"} every contact` }]
}

function map({ streets }: Here): Item {
  const name = "Map"
  const lacking = streets.filter((a) => a.have < a.of)
  if (lacking.length) return { name, mark: "look", says: `Built in. The street map of ${lacking.map((a) => a.name).join(", ")} is not complete` }
  return { name, mark: "ready", says: streets.length ? `Built in, with the street map of ${streets.map((a) => a.name).join(", ")}` : "Built in" }
}

/** Everything to look at, the worst first. */
export function readiness(here: Here, now: number): Item[] {
  const sig = here.profile?.activity?.split(" ")[0]
  const items: Item[] = [
    station(here),
    backup(here),
    clock(here),
    radio(here),
    ...shared(here),
    listOf(here, "parks", now, sig === "POTA" ? "missing" : "look"),
    listOf(here, "summits", now, sig === "SOTA" ? "missing" : "extra"),
    here.countries ? { name: "Country file", mark: "ready", says: "Read. Names the entity and zones of each call" } : { name: "Country file", mark: "look", says: "None. Calls have no entity or zone. Choose one in Settings" },
    listOf(here, "us", now, "extra"),
    listOf(here, "canada", now, "extra"),
    here.waiting > 0 ? { name: "Uploads", mark: "look", says: `${here.waiting} ${here.waiting === 1 ? "contact waits" : "contacts wait"} for a service. They stay queued while you are offline` } : { name: "Uploads", mark: "ready", says: "Nothing waits" },
    map(here),
    { name: "Awards and history", mark: "ready", says: "Counted from this log" },
  ]
  const order: Mark[] = ["missing", "look", "ready", "extra"]
  return items.sort((a, b) => order.indexOf(a.mark) - order.indexOf(b.mark))
}

export function readyLine(items: Item[]): string {
  const missing = items.filter((i) => i.mark === "missing").length
  const look = items.filter((i) => i.mark === "look").length
  if (!missing && !look) return "Ready to go offline"
  return [missing && `${missing} missing`, look && `${look} worth a look`].filter(Boolean).join(", ")
}
