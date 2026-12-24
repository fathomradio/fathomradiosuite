import { Button, UpdatePanel } from "@fathom/ui"
import { useEffect, useRef, useState } from "react"
import { active } from "./follow.ts"
import { ask, files, standing, status, type Ask, type Feed, type Kept, type Login, type Status, versions } from "./remote.ts"
import type { SourceReport } from "./sources.ts"

const NO_FILES: ReadonlyMap<string, Kept> = new Map()
const LOOK_MS = 5000
const BUSY_MS = 700

export interface Remote {
  status: Status | null
  files: ReadonlyMap<string, Kept>
  /** The local app served this page and no longer answers. */
  lost: boolean
  /** Returns why it was not done, or an empty string. */
  send: (what: Ask) => Promise<string>
}

/** Follow the local app. A page that it does not serve asks once and never again. */
export function useRemote(): Remote {
  const [now, setNow] = useState<Status | null>(null)
  const [kept, setKept] = useState(NO_FILES)
  const [lost, setLost] = useState(false)
  const have = useRef(NO_FILES)
  const look = useRef<() => void>(() => {})
  useEffect(() => {
    let timer = 0
    let over = false
    let seen = false
    const again = (ms: number) => { clearTimeout(timer); timer = window.setTimeout(run, ms) }
    async function run() {
      let next = LOOK_MS
      try {
        const s = await status()
        if (over || !s) return
        seen = true
        const f = await files(s, have.current)
        if (over) return
        have.current = f
        setNow(s)
        setKept(f)
        setLost(false)
        if (s.feeds.some(feed => feed.busy) || active(s.follow)) next = BUSY_MS
      } catch {
        if (over || !seen) return
        setLost(true)
      }
      again(next)
    }
    look.current = () => { if (seen) again(0) }
    void run()
    return () => { over = true; clearTimeout(timer) }
  }, [])
  const send = async (what: Ask) => {
    try {
      setNow(await ask(what))
      look.current()
      return ""
    } catch (e) { return e instanceof TypeError ? "The local app does not answer." : (e as Error).message }
  }
  return { status: now, files: kept, lost, send }
}

function AddAddress({ field, send }: { field: string; send: Remote["send"] }) {
  const [name, setName] = useState("")
  const [url, setUrl] = useState("")
  const [how, setHow] = useState<"none" | "password" | "token">("none")
  const [user, setUser] = useState("")
  const [secret, setSecret] = useState("")
  const [said, setSaid] = useState("")
  const add = async () => {
    const login: Login | null = how === "none" ? null : how === "token" ? { token: { token: secret } } : { password: { user, password: secret } }
    const wrong = await send({ do: "add", feed: { name, url, login } })
    setSaid(wrong)
    if (wrong) return
    setName("")
    setUrl("")
    setUser("")
    setSecret("")
    setHow("none")
  }
  const input = (label: string, value: string, change: (v: string) => void, type = "text") => (
    <label className="flex flex-col gap-1 text-xs text-muted">{label}
      <input type={type} className={`${field} w-full`} value={value} spellCheck={false} autoComplete="off" onChange={e => change(e.target.value)} />
    </label>
  )
  return (
    <details>
      <summary>Add an address</summary>
      <form className="flex flex-col gap-2 py-1" onSubmit={e => { e.preventDefault(); void add() }}>
        {input("Name", name, setName)}
        {input("Address of TLE, OMM JSON or OMM CSV, https only", url, setUrl)}
        <label className="flex flex-col gap-1 text-xs text-muted">Sign in
          <select className={field} value={how} onChange={e => { setHow(e.target.value as typeof how); setSecret("") }}>
            <option value="none">Not needed</option><option value="password">Name and password</option><option value="token">Token</option>
          </select>
        </label>
        {how === "password" && input("User name", user, setUser)}
        {how !== "none" && input(how === "token" ? "Token" : "Password", secret, setSecret, "password")}
        {how !== "none" && <p className="text-xs text-muted">It is kept in a file that only your account on this computer can read, and sent only to this address.</p>}
        <div><Button size="sm" variant="outline" type="submit" disabled={!name.trim() || !url.trim()}>Add and download</Button></div>
        {said && <p role="alert" className="text-amber">{said}</p>}
      </form>
    </details>
  )
}

const days = (seconds: number) => (seconds / 86400).toFixed(1)

/** What the local app downloads, when, and how that went. */
export function Downloads({ remote, reports, names, now, field, open }: {
  remote: Remote
  /** By source name. */
  reports: ReadonlyMap<string, SourceReport>
  /** The source name of each feed. */
  names: ReadonlyMap<string, string>
  now: number
  field: string
  open: boolean
}) {
  const [said, setSaid] = useState("")
  const { status: s, lost } = remote
  if (!s) {
    return (
      <details className="text-sm">
        <summary>Downloads</summary>
        <p className="py-1 text-xs text-muted">This page cannot download anything by itself. Start it with <code>fathomsatellite app</code> to fetch elements and transmitter data when you ask, or once a day.</p>
      </details>
    )
  }
  const send = async (what: Ask) => setSaid(await remote.send(what))
  const feeds = s.feeds.filter(f => !f.local)
  const locals = s.feeds.filter(f => f.local)
  const ready = !s.offline && feeds.some(f => f.on && !f.busy && f.wait <= 0)
  const row = (f: Feed) => {
    const r = reports.get(names.get(f.id) ?? "")
    return (
      <li key={f.id} className="border-b border-line py-1">
        <div className="flex items-center gap-2">
          {f.local ? <span className="min-w-0 flex-1 break-all font-medium">{f.name}</span> : (
            <label className="flex min-w-0 flex-1 items-center gap-2">
              <input type="checkbox" checked={f.on} onChange={e => void send({ do: "switch", id: f.id, on: e.target.checked })} />
              <span className="min-w-0 break-words font-medium">{f.name}</span>
            </label>
          )}
          {!f.local && <Button size="sm" variant="ghost" aria-label={`Refresh ${f.name}`} disabled={s.offline || f.busy || f.wait > 0} onClick={() => void send({ do: "refresh", id: f.id })}>Refresh</Button>}
          {f.own && <Button size="sm" variant="ghost" aria-label={`Remove ${f.name}`} onClick={() => void send({ do: "remove", id: f.id })}>Remove</Button>}
        </div>
        <p className="text-xs text-muted">{standing(f, now)}</p>
        {r && r.read > 0 && r.newest !== null && r.oldest !== null && (
          <p className="text-xs text-muted">{r.used} of {r.read} used, {days(now - r.newest)}{r.read > 1 ? ` to ${days(now - r.oldest)}` : ""} days old</p>
        )}
        {f.error && <p className="text-xs text-amber">{f.error}{f.halted ? ". It is not asked again until you do." : ""}</p>}
        {(f.credit || f.own || f.local) && <p className="break-all text-xs text-muted">{f.credit || f.from}{f.login ? ", with your login" : ""}</p>}
      </li>
    )
  }
  return (
    <details className="max-h-96 shrink-0 overflow-y-auto text-sm" open={open || undefined}>
      <summary>Downloads ({s.offline ? "offline" : s.daily ? "once a day" : "only when you ask"}){s.newer && `, version ${s.newer} is out`}</summary>
      {lost && <p role="alert" className="py-1 text-amber">The local app does not answer. What was downloaded is still used.</p>}
      <div className="flex flex-wrap items-center gap-3 py-1">
        <Button size="sm" variant="outline" disabled={!ready} onClick={() => void send({ do: "refresh", id: null })}>Refresh all now</Button>
        <label className="flex items-center gap-1"><input type="checkbox" checked={s.daily} onChange={e => void send({ do: "daily", on: e.target.checked })} /> Refresh once a day</label>
        <label className="flex items-center gap-1"><input type="checkbox" checked={s.offline} onChange={e => void send({ do: "offline", on: e.target.checked })} /> Work offline</label>
      </div>
      {s.offline && <p className="py-1 text-xs text-muted">No site is asked and no announcement goes to a phone. Predictions, watched files, the station and the other apps go on. Your choices above come back when you go online.</p>}
      {said && <p role="alert" className="py-1 text-amber">{said}</p>}
      <ul>{feeds.map(row)}</ul>
      {locals.length > 0 && <><p className="pt-1 text-xs text-muted">Watched files, read again when they change</p><ul>{locals.map(row)}</ul></>}
      <AddAddress field={field} send={remote.send} />
      <h3 className="pt-2 font-medium">New versions</h3>
      <UpdatePanel key={s.newer} {...versions} className="py-1" />
      <p className="py-1 text-xs text-muted">A request names only the file. Your location stays on this computer. No site is asked more than once in 2 hours. Elements you open or paste yourself can be put first under Elements.</p>
    </details>
  )
}
