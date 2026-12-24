import { Button, cn } from "@fathom/ui"
import { useEffect, useMemo, useRef, useState, type RefObject } from "react"
import { createPortal } from "react-dom"

import README from "../README.md?raw"
import type { Backend } from "./api.ts"
import type { BusView } from "./bus.ts"
import { articles, findIn, type Block, type Inline } from "./manual.ts"
import { redact, supportReport, type AppFacts, type Part } from "./support.ts"

const MANUAL = articles(README)
const PLACE_KEY = "fathomlogger.help.place"
type Tab = "manual" | "keys" | "app"
type Place = { tab: Tab; article: string | null; top: number }

function readPlace(): Place {
  try {
    const v = JSON.parse(localStorage.getItem(PLACE_KEY) ?? "null") as Partial<Place> | null
    if (v && (v.tab === "manual" || v.tab === "keys" || v.tab === "app")) {
      return { tab: v.tab, article: MANUAL.some((a) => a.id === v.article) ? v.article! : null, top: Number(v.top) || 0 }
    }
  } catch { /* unreadable: the keys, as before there was a manual */ }
  return { tab: "keys", article: null, top: 0 }
}

/** The manual, the keys, and what to send when something is wrong. */
export function HelpPanel({ backend, keys, bus, offline, known }: { backend: Backend; keys: readonly [string, string][]; bus: BusView; offline: boolean; known: readonly (string | null | undefined)[] }) {
  const [place, setPlace] = useState(readPlace)
  useEffect(() => localStorage.setItem(PLACE_KEY, JSON.stringify(place)), [place])
  const go = (next: Partial<Place>) => setPlace((p) => ({ ...p, top: 0, ...next }))
  return (
    <div className="flex flex-col gap-3 text-sm">
      <div role="group" aria-label="Help" className="flex flex-wrap gap-1">
        {([["manual", "Manual"], ["keys", "Keys"], ["app", "This app"]] as const).map(([tab, name]) => (
          <Button key={tab} size="sm" variant={place.tab === tab ? "outline" : "ghost"} aria-pressed={place.tab === tab} onClick={() => go({ tab })}>{name}</Button>
        ))}
      </div>
      {place.tab === "manual" ? <Manual place={place} onPlace={go} /> : place.tab === "keys" ? <Keys keys={keys} /> : <ThisApp backend={backend} bus={bus} offline={offline} known={known} />}
    </div>
  )
}

function Manual({ place, onPlace }: { place: Place; onPlace: (next: Partial<Place>) => void }) {
  const [query, setQuery] = useState("")
  const hits = useMemo(() => findIn(MANUAL, query), [query])
  const article = MANUAL.find((a) => a.id === place.article)
  const text: RefObject<HTMLDivElement | null> = useRef(null)
  // Back to where the operator stopped reading.
  useEffect(() => { if (text.current) text.current.scrollTop = place.top }, [article])
  if (article) {
    return (
      <>
        <div className="flex items-center gap-2">
          <Button size="sm" variant="ghost" onClick={() => onPlace({ article: null })}>All articles</Button>
          <h3 className="font-medium">{article.title}</h3>
        </div>
        <div ref={text} tabIndex={0} role="region" aria-label={article.title} className="flex max-h-[60vh] flex-col gap-3 overflow-y-auto pr-2 leading-relaxed" onScroll={(e) => onPlace({ top: Math.round(e.currentTarget.scrollTop) })}>
          {article.blocks.map((b, i) => <Shown key={i} block={b} />)}
        </div>
      </>
    )
  }
  return (
    <>
      <input type="search" aria-label="Search the manual" placeholder="Search the manual" autoFocus className="h-8 rounded-md border border-line bg-panel px-2" value={query} onChange={(e) => setQuery(e.target.value)} />
      <ul aria-label="Articles" className="flex max-h-[55vh] flex-col overflow-y-auto">
        {hits.map(({ article: a, around }) => (
          <li key={a.id}>
            <button type="button" className="w-full rounded px-2 py-1 text-left hover:bg-line/40 focus-visible:outline-2" onClick={() => onPlace({ article: a.id })}>
              {a.title}{around && <span className="block text-xs text-muted">{around}</span>}
            </button>
          </li>
        ))}
      </ul>
      {!hits.length && <p className="text-muted">No article has all of these words.</p>}
    </>
  )
}

const Words = ({ parts }: { parts: Inline[] }) => parts.map((p, i) => p.kind === "code" ? <code key={i} className="rounded bg-line/40 px-1 font-mono text-xs">{p.text}</code> : p.kind === "strong" ? <strong key={i} className="font-medium">{p.text}</strong> : p.text)

function Shown({ block }: { block: Block }) {
  if (block.kind === "h3") return <h4 className="mt-2 font-medium"><Words parts={block.text} /></h4>
  if (block.kind === "p") return <p><Words parts={block.text} /></p>
  if (block.kind === "code") return <pre className="overflow-x-auto rounded border border-line p-2 font-mono text-xs">{block.text}</pre>
  if (block.kind === "table") {
    return (
      <div className="overflow-x-auto">
        <table className="text-left"><thead><tr>{block.head.map((c, i) => <th key={i} className="border-b border-line py-1 pr-4 font-medium"><Words parts={c} /></th>)}</tr></thead>
          <tbody>{block.rows.map((r, i) => <tr key={i}>{r.map((c, j) => <td key={j} className="border-b border-line py-1 pr-4 align-top"><Words parts={c} /></td>)}</tr>)}</tbody></table>
      </div>
    )
  }
  const List = block.ordered ? "ol" : "ul"
  return <List className={cn("flex flex-col gap-1 pl-5", block.ordered ? "list-decimal" : "list-disc")}>{block.items.map((i, n) => <li key={n} className={cn(i.deep && "ml-5")}><Words parts={i.text} /></li>)}</List>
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
