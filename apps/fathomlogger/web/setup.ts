// The first steps on a new computer. It only says what is set and what is
// not. Every step can be left out, and none is needed to log a contact.

import type { FilesView, Profile } from "./api.ts"
import type { BusView } from "./bus.ts"

/** Where a step is done: a heading of Settings, or the log files. */
export type StepPlace = "Station" | "Radio" | "Spots" | "Call files" | "Import" | "files"
export type Step = { name: string; done: boolean; says: string; place: StepPlace; act: string }

export type Now = {
  profile: Profile | null
  files: Pick<FilesView, "backup" | "backupProblem" | "files"> | null
  bus: Pick<BusView, "connected" | "owner" | "rig" | "decoders" | "spotsOn">
  countries: boolean
  contacts: number
}

function radio({ bus }: Now): Omit<Step, "name" | "place" | "act"> {
  if (!bus.connected) return { done: false, says: "Fathom Station is not running on this computer. Start it from any Fathom app, or type the frequency and mode yourself" }
  if (!bus.owner) return { done: false, says: "No radio is connected. Choose one on the Station page" }
  if (!bus.rig || bus.rig.stale) return { done: false, says: "The radio is not responding. The Station page says why" }
  return { done: true, says: `Answers, through ${bus.owner}` }
}

export function setupSteps(now: Now): Step[] {
  const { profile, files, bus } = now
  const lacks = [!profile?.call && "a call", !profile?.grid && "a grid"].filter(Boolean).join(" and ")
  const decoders = bus.decoders ?? []
  const loaded = files?.files.length ?? 0
  return [
    { name: "Your station", place: "Station", act: "Enter it", done: !lacks, says: lacks ? `Needs ${lacks}. The grid gives distances and bearings` : `${profile!.call} in ${profile!.grid}` },
    { name: "Radio", place: "Radio", act: "Show", ...radio(now) },
    {
      name: "Decoders", place: "Spots", act: "Show", done: decoders.length > 0 && bus.spotsOn,
      says: !bus.spotsOn ? "Turn on spots from the other Fathom apps to list what your decoders hear"
        : decoders.length ? `Heard from ${decoders.map((d) => d.program).join(", ")}`
        : "None found yet. FathomDigital and FathomCW connect automatically. In WSJT-X, send UDP reports to the address shown on the Station page",
    },
    { name: "Earlier contacts", place: "Import", act: "Import them", done: now.contacts > 0 || loaded > 0, says: now.contacts ? `${now.contacts.toLocaleString("en-US")} in the log` : loaded ? "The log of another program is open" : "Import an ADIF file, so that awards and earlier contacts are known" },
    { name: "Country file", place: "Call files", act: "Choose it", done: now.countries, says: now.countries ? "Read" : "Gives each call its entity and zones" },
    { name: "Backup", place: "files", act: "Turn it on", done: !!files?.backup && !files.backupProblem, says: files?.backupProblem || (files?.backup ? `Each contact is also written to ${files.backup}` : "A second copy of each contact, best on a USB stick") },
  ]
}

export const setupLine = (steps: readonly Step[]): string => {
  const left = steps.filter((s) => !s.done).length
  return left === 0 ? "Everything is set" : `${steps.length - left} of ${steps.length} are set. The others can wait`
}
