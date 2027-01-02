import { Button, HelpWindow, LogView, Manual, SupportReport, type HelpTab } from "@fathom/ui"
import { articles } from "@fathom/ui/manual"
import type { Part } from "@fathom/ui/support"
import { useEffect, useState } from "react"

import README from "../README.md?raw"
import type { Backend } from "./api.ts"
import type { BusView } from "./bus.ts"
import { windowZoom } from "./zoom.ts"
import { supportReport, type AppFacts } from "./support.ts"

/** Parts for people who build the app rather than use it stay out. */
const MANUAL = articles(README, ["What the engine does", "Layout", "Building", "License"])
const PLACE_KEY = "fathomlogger.help.place"
const MAP_KEYS = [["1 to 4", "Show or hide a layer, as numbered above the map"], ["Alt+1 to Alt+6", "Go to a saved view"], ["Arrow keys", "Move the map"], ["+ / −", "Zoom in or out"], ["0", "The whole map"]] as const

const START = [
  "Press **Set my callsign…** at the top and enter your callsign and grid square. Every contact you log carries them.",
  "Connect the radio on the Station page to have frequency and mode filled in. Without it, type them at the top.",
  "Type the other station's callsign in **Call**. You see at once whether you worked them before.",
  "Correct the signal reports if needed, then press **Enter** or **Log contact**. The contact appears in the log below.",
  "To fix or delete a contact, double-click it in the log.",
  "To bring in an earlier log, open **Settings**, then **Log files**, and press **Import ADIF…**. Uploads to LoTW, eQSL and others are under **Online services**, and start only when you turn them on.",
]

/** The manual, the keys, and what to send when something is wrong. */
export function HelpPanel({ open, onClose, keys, ...about }: { open: HelpTab | null; onClose: () => void; backend: Backend; keys: readonly [string, string][]; bus: BusView; offline: boolean; known: readonly (string | null | undefined)[] }) {
  return (
    <HelpWindow
      app="FathomLogger" start={START} desktop={windowZoom !== null} open={open} onClose={onClose}
      manual={<Manual articles={MANUAL} storageKey={PLACE_KEY} />}
      keys={[{ title: "Logging", keys }, { title: "Map, while it has the focus", keys: MAP_KEYS }]}
      internetNote="Stay offline, in Settings under System, pauses all of them at once."
      about={<ThisApp {...about} />}
    />
  )
}

function ThisApp({ backend, bus, offline, known }: { backend: Backend; bus: BusView; offline: boolean; known: readonly (string | null | undefined)[] }) {
  const [facts, setFacts] = useState<AppFacts | null>(null)
  const [said, setSaid] = useState("")
  useEffect(() => { backend.facts().then(setFacts, (e) => setSaid(String(e))) }, [backend])
  const own = [...known, facts?.path]
  const make = async () => {
    // One that does not answer is told as such and holds nothing up.
    const parts = async (name: string, of: Promise<Part[]>): Promise<Part[]> => of.catch((e) => [{ name, problem: String(e) }])
    const all = await Promise.all([
      parts("Uploads", backend.syncStatus().then((all) => all.map((t) => ({ name: t.name, on: t.on, waiting: t.waiting, failed: t.failed + t.conflicts, problem: t.lastError })))),
      parts("Lists", backend.lists().then((all) => all.filter((l) => l.rows || l.problem).map((l) => ({ name: `List ${l.kind}`, problem: l.problem })))),
      parts("Parks", backend.parksFeed().then((p) => [{ name: "Parks feed", on: p.on, problem: p.problem }])),
      parts("WWFF", backend.floraFeed().then((f) => [{ name: "WWFF feed", on: f.on, problem: f.problem }])),
      parts("Phone", backend.phones().then((all) => all.map((p) => ({ name: `Phone ${p.service}`, on: p.on, waiting: p.waiting, problem: p.problem })))),
      parts("Backup", backend.backupProblem().then((problem) => [{ name: "Backup", problem }])),
    ])
    const rig = bus.rig
    return supportReport({
      now: Date.now(), facts: facts!, engine: navigator.userAgent, offline, station: bus.connected,
      radio: !rig ? "none" : rig.stale ? "not responding" : "answers", known: own,
      parts: [...all.flat(), { name: "DX cluster", on: !!bus.clusters?.length }, { name: "Heard stations", on: bus.historyOn, problem: bus.historyProblem }],
    })
  }
  const attempt = (work: Promise<string | null | void>, done: string) => work.then((r) => r !== null && setSaid(done), (e) => setSaid(String(e)))
  return (
    <div className="flex flex-col gap-3">
      {facts && (
        <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
          <dt className="text-muted">Version</dt><dd>{facts.version}, {facts.os} {facts.arch}</dd>
          <dt className="text-muted">Fathom Station</dt><dd>{bus.connected ? "Connected" : "Not connected"}</dd>
          <dt className="text-muted">Log</dt>
          <dd className="flex flex-wrap items-center gap-2"><code className="break-all font-mono text-xs">{facts.path || "Not in a file"}</code>
            {facts.path && <Button size="sm" variant="outline" onClick={() => attempt(backend.showLogFile(), "")}>Show in folder</Button>}</dd>
        </dl>
      )}
      <SupportReport make={make} known={own} save={(text) => backend.saveReport(text)} name="fathomlogger-report" disabled={!facts} />
      <LogView look={backend.diagnosis} openFolder={backend.showDataFolder} known={own} />
      {said && <p role="status" className="text-xs text-muted">{said}</p>}
    </div>
  )
}
