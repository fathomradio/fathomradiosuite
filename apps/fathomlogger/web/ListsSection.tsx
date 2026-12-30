import { Button } from "@fathom/ui"
import { useEffect, useState } from "react"

import type { Backend, ListKind, ListView, Member, Place } from "./api.ts"
import { listNote, LISTS, memberText, onlyFromFile, placeHistory, placeText } from "./lists.ts"
import { looksWhole } from "./lookup.ts"

/** Which lists to fetch and keep, in Settings. */
export function ListsSection({ backend }: { backend: Backend }) {
  const [lists, setLists] = useState<ListView[]>([])
  const [busy, setBusy] = useState<ListKind | null>(null)
  const [said, setSaid] = useState("")
  useEffect(() => {
    let live = true
    backend.lists().then((l) => live && setLists(l), (e) => live && setSaid(String(e)))
    return () => { live = false }
  }, [backend])
  const run = (kind: ListKind, work: Promise<ListView[]>) => {
    setBusy(kind)
    setSaid("")
    work.then(setLists, (e) => setSaid(`${LISTS[kind].name}: ${String(e)}`)).finally(() => setBusy(null))
  }
  return (
    <section aria-label="Lists" className="mb-6">
      <h3 className="mb-2 text-sm font-medium">Lists of users, calls, parks and summits</h3>
      <p className="mb-2 text-xs text-muted">Each is a public list, fetched from its own site when you press Fetch and kept on this computer for when you are offline. The parks you hunted come from a file you pick. Nothing about you is sent.</p>
      <ul className="flex flex-col gap-2">
        {lists.map((l) => (
          <li key={l.kind} aria-label={LISTS[l.kind].name} className="text-sm">
            <div className="flex flex-wrap items-center gap-2">
              <span className="mr-auto">{LISTS[l.kind].name}</span>
              {!onlyFromFile(l.kind) && <Button size="sm" variant="outline" disabled={busy !== null} onClick={() => run(l.kind, backend.fetchList(l.kind))}>{busy === l.kind ? "Fetching…" : l.rows ? "Fetch again" : "Fetch"}</Button>}
              <Button size="sm" variant="ghost" disabled={busy !== null} onClick={() => run(l.kind, backend.readList(l.kind))}>From a file…</Button>
              {l.rows > 0 && <Button size="sm" variant="ghost" disabled={busy !== null} onClick={() => run(l.kind, backend.forgetList(l.kind))}>Delete</Button>}
            </div>
            <p className="text-xs text-muted">{LISTS[l.kind].about} {listNote(l, Date.now())}.</p>
            {l.rows > 0 && !onlyFromFile(l.kind) && <label className="flex items-center gap-2 text-xs text-muted"><input type="checkbox" checked={l.fresh} onChange={(e) => run(l.kind, backend.keepListFresh(l.kind, e.target.checked))} />Fetch again each week</label>}
            {l.problem && <p role="alert" className="text-xs text-amber">{l.problem}</p>}
          </li>
        ))}
      </ul>
      {said && <p role="alert" className="mt-1 text-xs text-amber">{said}</p>}
    </section>
  )
}

/** What the lists and the log say of the call and the first park or summit on the entry line. */
export function ListedLine({ backend, call, reference, renew }: { backend: Backend; call: string; reference: string; /** Changes when a list may have. */ renew: boolean }) {
  const [member, setMember] = useState<Member | undefined>()
  const [place, setPlace] = useState<{ place: Place; history: string } | null>(null)
  const who = call.trim().toUpperCase()
  const ref = reference.split(",")[0]!.trim().toUpperCase()
  useEffect(() => {
    setMember(undefined)
    if (!looksWhole(who)) return
    let live = true
    backend.members([who]).then((m) => live && setMember(m[who]), () => {})
    return () => { live = false }
  }, [backend, who, renew])
  useEffect(() => {
    setPlace(null)
    if (ref.length < 6) return
    let live = true
    void backend.place(ref).then(async (found) => {
      if (!found) return
      const rows = await backend.search(`${ref.includes("/") ? "summit" : "park"}:${ref}`)
      if (live) setPlace({ place: found, history: placeHistory(rows, new Date().toISOString().slice(0, 10)) })
    }).catch(() => {})
    return () => { live = false }
  }, [backend, ref, renew])
  const text = memberText(member)
  if (!text && !place) return null
  return (
    <div aria-label="From the lists" className="mt-1 text-xs text-muted">
      {text && <div>{who}: {text}</div>}
      {place && <div><span className="font-mono">{place.place.reference}</span> {placeText(place.place)} · {place.history}</div>}
    </div>
  )
}

/** Where the station takes card requests, a way there. The page opens in the browser, and the operator asks there. */
export function CardRequest({ backend, call }: { backend: Backend; call: string }) {
  const [takes, setTakes] = useState(false)
  const [problem, setProblem] = useState("")
  useEffect(() => {
    let live = true
    backend.members([call]).then((m) => live && setTakes(m[call]?.oqrs === true), () => {})
    return () => { live = false }
  }, [backend, call])
  if (!takes) return null
  return (
    <p className="flex flex-wrap items-center gap-2 text-xs text-muted">
      {call} takes card requests at Club Log.
      <Button type="button" size="sm" variant="outline" onClick={() => backend.askForCard(call).then(() => setProblem(""), (e) => setProblem(String(e)))}>Ask for a card…</Button>
      {problem ? <span role="alert" className="text-amber">{problem}</span> : "It opens in your browser. Nothing is sent from here."}
    </p>
  )
}
