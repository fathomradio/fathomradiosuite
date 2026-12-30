import { Button, canPicture, InternetList, KeyList, LogView, Manual, PICTURE_KEYS, SupportReport, ZOOM_KEYS } from "@fathom/ui"
import { articles } from "@fathom/ui/manual"
import type { Part } from "@fathom/ui/support"
import { useEffect, useState } from "react"

import README from "../README.md?raw"
import type { Backend } from "./api.ts"
import type { BusView } from "./bus.ts"
import { supportReport, type AppFacts } from "./support.ts"

/** Parts for people who build the app rather than use it stay out. */
const MANUAL = articles(README, ["What the engine does", "Layout", "Building", "License"])
const PLACE_KEY = "fathomlogger.help.place"
const TAB_KEY = "fathomlogger.help.tab"
type Tab = "manual" | "keys" | "app"

function readTab(): Tab {
  const v = localStorage.getItem(TAB_KEY)
  return v === "manual" || v === "app" ? v : "keys"
}

const MAP_KEYS = [["1 to 4", "Show or hide a layer, as numbered above the map"], ["Alt+1 to Alt+6", "Go to a kept view"], ["Arrow keys", "Move the map"], ["+ / −", "Zoom in or out"], ["0", "The whole map"]] as const

/** The manual, the keys, and what to send when something is wrong. */
export function HelpPanel({ backend, keys, bus, offline, known }: { backend: Backend; keys: readonly [string, string][]; bus: BusView; offline: boolean; known: readonly (string | null | undefined)[] }) {
  const [tab, setTab] = useState(readTab)
  useEffect(() => localStorage.setItem(TAB_KEY, tab), [tab])
  return (
    <div className="flex flex-col gap-3 text-sm">
      <div role="group" aria-label="Help" className="flex flex-wrap gap-1">
        {([["manual", "Manual"], ["keys", "Keyboard shortcuts"], ["app", "About and support"]] as const).map(([id, name]) => (
          <Button key={id} size="sm" variant={tab === id ? "outline" : "ghost"} aria-pressed={tab === id} onClick={() => setTab(id)}>{name}</Button>
        ))}
      </div>
      {tab === "manual" ? <Manual articles={MANUAL} storageKey={PLACE_KEY} /> : tab === "keys" ? <KeyList app="FathomLogger" groups={[{ title: "Logging", keys }, { title: "Window", keys: [...ZOOM_KEYS, ...(canPicture() ? PICTURE_KEYS : [])] }, { title: "Map, while it has the focus", keys: MAP_KEYS }]} /> : <ThisApp backend={backend} bus={bus} offline={offline} known={known} />}
    </div>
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
      radio: !rig ? "none" : rig.stale ? "does not answer" : "answers", known: own,
      parts: [...all.flat(), { name: "DX cluster", on: !!bus.clusters?.length }, { name: "Heard stations", on: bus.historyOn, problem: bus.historyProblem }],
    })
  }
  const attempt = (work: Promise<string | null | void>, done: string) => work.then((r) => r !== null && setSaid(done), (e) => setSaid(String(e)))
  return (
    <div className="flex flex-col gap-3">
      {facts && (
        <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
          <dt className="text-muted">Version</dt><dd>{facts.version}, {facts.os} {facts.arch}</dd>
          <dt className="text-muted">Station program</dt><dd>{bus.connected ? "Connected" : "Not connected"}</dd>
          <dt className="text-muted">Log</dt>
          <dd className="flex flex-wrap items-center gap-2"><code className="break-all font-mono text-xs">{facts.path || "Not in a file"}</code>
            {facts.path && <Button size="sm" variant="outline" onClick={() => attempt(backend.showLogFile(), "")}>Show the file</Button>}</dd>
        </dl>
      )}
      <section>
        <h3 className="mb-2 font-medium">Network activity</h3>
        <InternetList app="FathomLogger" />
        <p className="mt-2 text-muted">Keep off the internet, in Settings under Going offline, pauses all of them at once.</p>
      </section>
      <SupportReport make={make} known={own} save={(text) => backend.saveReport(text)} name="fathomlogger-report" disabled={!facts} />
      <LogView look={backend.diagnosis} openFolder={backend.showDataFolder} known={own} />
      {said && <p role="status" className="text-xs text-muted">{said}</p>}
    </div>
  )
}
