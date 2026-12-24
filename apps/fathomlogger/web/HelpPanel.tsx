import { Button, cn, Manual } from "@fathom/ui"
import { articles } from "@fathom/ui/manual"
import { useEffect, useState } from "react"
import { createPortal } from "react-dom"

import README from "../README.md?raw"
import type { Backend } from "./api.ts"
import type { BusView } from "./bus.ts"
import { redact, supportReport, type AppFacts, type Part } from "./support.ts"

/** Parts for people who build the app rather than use it stay out. */
const MANUAL = articles(README, ["What the engine does", "Layout", "Building", "License"])
const PLACE_KEY = "fathomlogger.help.place"
const TAB_KEY = "fathomlogger.help.tab"
type Tab = "manual" | "keys" | "app"

function readTab(): Tab {
  const v = localStorage.getItem(TAB_KEY)
  return v === "manual" || v === "app" ? v : "keys"
}

/** The manual, the keys, and what to send when something is wrong. */
export function HelpPanel({ backend, keys, bus, offline, known }: { backend: Backend; keys: readonly [string, string][]; bus: BusView; offline: boolean; known: readonly (string | null | undefined)[] }) {
  const [tab, setTab] = useState(readTab)
  useEffect(() => localStorage.setItem(TAB_KEY, tab), [tab])
  return (
    <div className="flex flex-col gap-3 text-sm">
      <div role="group" aria-label="Help" className="flex flex-wrap gap-1">
        {([["manual", "Manual"], ["keys", "Keys"], ["app", "This app"]] as const).map(([id, name]) => (
          <Button key={id} size="sm" variant={tab === id ? "outline" : "ghost"} aria-pressed={tab === id} onClick={() => setTab(id)}>{name}</Button>
        ))}
      </div>
      {tab === "manual" ? <Manual articles={MANUAL} storageKey={PLACE_KEY} /> : tab === "keys" ? <Keys keys={keys} /> : <ThisApp backend={backend} bus={bus} offline={offline} known={known} />}
    </div>
  )
}

const KeyTable = ({ keys, paper }: { keys: readonly [string, string][]; paper?: boolean }) => (
  <table className={cn("text-sm", paper && "bg-white text-black")}>
    {paper && <caption className="pb-2 text-left font-medium">Fathom Logger keys</caption>}
    <tbody>
      {keys.map(([key, what]) => (
        <tr key={key} className="break-inside-avoid">
          <th scope="row" className={cn("pr-6 text-left align-top font-mono font-normal", !paper && "text-amber")}>{key}</th>
          <td className="py-1">{what}</td>
        </tr>
      ))}
    </tbody>
  </table>
)

function Keys({ keys }: { keys: readonly [string, string][] }) {
  const paper = document.getElementById("print-area")
  return (
    <>
      <div><Button size="sm" variant="outline" onClick={() => window.print()}>Print…</Button></div>
      <KeyTable keys={keys} />
      {paper && createPortal(<KeyTable keys={keys} paper />, paper)}
    </>
  )
}

function ThisApp({ backend, bus, offline, known }: { backend: Backend; bus: BusView; offline: boolean; known: readonly (string | null | undefined)[] }) {
  const [facts, setFacts] = useState<AppFacts | null>(null)
  const [report, setReport] = useState<string | null>(null)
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
      parts("Phone", backend.phones().then((all) => all.map((p) => ({ name: `Phone ${p.service}`, on: p.on, waiting: p.waiting, problem: p.problem })))),
      parts("Backup", backend.backupProblem().then((problem) => [{ name: "Backup", problem }])),
    ])
    const rig = bus.rig
    setReport(supportReport({
      now: Date.now(), facts: facts!, engine: navigator.userAgent, offline, station: bus.connected,
      radio: !rig ? "none" : rig.stale ? "does not answer" : "answers", known: own,
      parts: [...all.flat(), { name: "DX cluster", on: bus.cluster !== null }, { name: "Heard stations", on: bus.historyOn, problem: bus.historyProblem }],
    }))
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
      <h3 className="font-medium">Report for support</h3>
      <p className="text-muted">Says how this app is set and what went wrong. Calls, names, grids, addresses, files and accounts are left out. Read it before you give it to someone: nothing is sent by the app.</p>
      <div><Button size="sm" variant="outline" disabled={!facts} onClick={() => void make()}>{report === null ? "Make a report" : "Make it again"}</Button></div>
      {report !== null && (
        <>
          <textarea aria-label="Report" rows={14} spellCheck={false} className="w-full rounded-md border border-line bg-panel p-2 font-mono text-xs" value={report} onChange={(e) => setReport(e.target.value)} />
          <div className="flex flex-wrap gap-2">
            <Button size="sm" onClick={() => attempt(backend.saveReport(report), "Saved")}>Save…</Button>
            <Button size="sm" variant="outline" onClick={() => attempt(navigator.clipboard.writeText(report), "Copied")}>Copy</Button>
            <Button size="sm" variant="ghost" onClick={() => setReport(redact(report, own))}>Clean what I wrote</Button>
          </div>
        </>
      )}
      {said && <p role="status" className="text-xs text-muted">{said}</p>}
    </div>
  )
}
