// The first steps on a new computer. It only says what is set and what is
// not. Every step can be left out, and none is needed to log a contact.

import type { FilesView, Profile } from "./api.ts"
import type { BusView } from "./bus.ts"

/** Where a step is done: a heading of Settings, or the log files. */
export type StepPlace = "Station" | "Radio" | "Spots" | "Call files" | "ADIF" | "files"
export type Step = { name: string; done: boolean; says: string; place: StepPlace; act: string }

export type Now = {
  profile: Profile | null
  files: Pick<FilesView, "backup" | "backupProblem" | "files"> | null
  bus: Pick<BusView, "connected" | "owner" | "rig" | "decoders" | "spotsOn">
  countries: boolean
  contacts: number
}

function radio({ bus }: Now): Omit<Step, "name" | "place" | "act"> {
  if (!bus.connected) return { done: false, says: "No station runs on this computer. Start it from any Fathom app, or type frequency and mode by hand" }
  if (!bus.owner) return { done: false, says: "The station has no radio. Choose one on its panel" }
  if (!bus.rig || bus.rig.stale) return { done: false, says: "The radio does not answer. Its panel says why" }
  return { done: true, says: `Answers, through ${bus.owner}` }
}

export function setupSteps(now: Now): Step[] {
  const { profile, files, bus } = now
  const lacks = [!profile?.call && "a call", !profile?.grid && "a grid"].filter(Boolean).join(" and ")
  const decoders = bus.decoders ?? []
  const loaded = files?.files.length ?? 0
  return [
    { name: "Your station", place: "Station", act: "Enter it", done: !lacks, says: lacks ? `Needs ${lacks}. The grid gives distances and bearings` : `${profile!.call} in ${profile!.grid}` },
    { name: "Radio", place: "Radio", act: "Look", ...radio(now) },
    {
      name: "Decoders", place: "Spots", act: "Look", done: decoders.length > 0 && bus.spotsOn,
      says: !bus.spotsOn ? "Turn on spots from suite apps, and what your decoders hear is listed here"
        : decoders.length ? `Heard from ${decoders.map((d) => d.program).join(", ")}`
        : "None has been heard from. FathomDigital and FathomCW are found by themselves. In WSJT-X, turn on its UDP reports to the address on the station panel",
    },
    { name: "Earlier contacts", place: "ADIF", act: "Bring them in", done: now.contacts > 0 || loaded > 0, says: now.contacts ? `${now.contacts.toLocaleString("en-US")} in the log` : loaded ? "The log of another program is read" : "Import an ADIF file, so that awards and earlier contacts are known" },
    { name: "Country file", place: "Call files", act: "Choose it", done: now.countries, says: now.countries ? "Read" : "Gives each call its entity and zones" },
    { name: "Backup", place: "files", act: "Turn it on", done: !!files?.backup && !files.backupProblem, says: files?.backupProblem || (files?.backup ? `Each contact is also written to ${files.backup}` : "A second copy of each contact, best on a USB stick") },
  ]
}

export const setupLine = (steps: readonly Step[]): string => {
  const left = steps.filter((s) => !s.done).length
  return left === 0 ? "Everything is set" : `${steps.length - left} of ${steps.length} are set. The others can wait`
}
