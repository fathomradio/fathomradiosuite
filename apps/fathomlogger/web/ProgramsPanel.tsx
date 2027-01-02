import { Button } from "@fathom/ui"
import { useEffect, useRef, useState } from "react"

import type { Backend, ContestLogSettings, ContestLogView, OtherProgram, ProgramView, RadioHolderSettings, RadioHolderView } from "./api.ts"
import { contestLogNote, FORMS, HOLDERS, holderNote, NEW_PROGRAM, programNote, TAKES } from "./programs.ts"

/** The logging programs that are told about each new contact. */
export function ProgramsPanel({ backend, field }: { backend: Backend; field: string }) {
  const [view, setView] = useState<ProgramView[] | null>(null)
  const [draft, setDraft] = useState<OtherProgram>(NEW_PROGRAM)
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null)
  const live = useRef(true)
  useEffect(() => {
    live.current = true
    // What came of a contact is known a moment after it is logged.
    const read = () => backend.programs().then((v) => live.current && setView(v), (e) => live.current && setSaid({ ok: false, text: String(e) }))
    read()
    const every = setInterval(read, 3_000)
    return () => {
      live.current = false
      clearInterval(every)
    }
  }, [backend])
  if (!view) return <p className="text-sm text-muted">Reading…</p>
  const plain = ({ name, address, form, takes, on, fromWsjtx, fromContestLog }: OtherProgram): OtherProgram => ({ name, address, form, takes, on, fromWsjtx, fromContestLog })
  const keep = (next: OtherProgram[], after?: () => void) =>
    backend.setPrograms(next.map(plain)).then(
      (v) => {
        setView(v)
        setSaid(null)
        after?.()
      },
      (e) => setSaid({ ok: false, text: String(e) }),
    )
  const change = (address: string, part: Partial<OtherProgram>) => keep(view.map((p) => (p.address === address ? { ...p, ...part } : p)))
  const choices = (p: OtherProgram, onChange: (part: Partial<OtherProgram>) => void) => (
    <>
      <label className="flex flex-col gap-1 text-xs text-muted">Sent as
        <select className={`${field} font-sans`} value={p.form} onChange={(e) => onChange({ form: e.target.value as OtherProgram["form"] })}>
          {FORMS.map(([k, label]) => <option key={k} value={k}>{label}</option>)}
        </select>
      </label>
      <label className="flex flex-col gap-1 text-xs text-muted">Contacts
        <select className={`${field} font-sans`} value={p.takes} onChange={(e) => onChange({ takes: e.target.value as OtherProgram["takes"] })}>
          {TAKES.map(([k, label]) => <option key={k} value={k}>{label}</option>)}
        </select>
      </label>
    </>
  )
  return (
    <div className="flex flex-col gap-4 text-sm">
      <FromN1mm backend={backend} field={field} />
      <HeldRadio backend={backend} field={field} />
      <h3 className="font-medium">Tell other programs</h3>
      <p className="text-xs text-muted">Each contact that is new in this log goes to the programs that are on, once, as it is logged. Imports, corrections and deletions do not. Switch the other program's own sending to this log off, or a contact can be in one of them twice.</p>
      {view.map((p) => (
        <div key={p.address} role="group" aria-label={p.name} className="rounded border border-line p-2">
          <div className="flex flex-wrap items-center gap-2">
            <label className="flex items-center gap-2 font-medium">
              <input type="checkbox" role="switch" aria-checked={p.on} checked={p.on} onChange={(e) => change(p.address, { on: e.target.checked })} />
              {p.name}
            </label>
            <span className="font-mono text-xs text-muted">{p.address}</span>
            <span className="ml-auto flex gap-1">
              <Button size="sm" variant="outline" onClick={() => backend.tellAgain(p.address).then((text) => setSaid({ ok: true, text }), (e) => setSaid({ ok: false, text: String(e) }))}>Send the last contact</Button>
              <Button size="sm" variant="ghost" onClick={() => keep(view.filter((o) => o.address !== p.address))}>Remove</Button>
            </span>
          </div>
          <div className="mt-2 flex flex-wrap items-end gap-3">
            {choices(p, (part) => change(p.address, part))}
            <label className="flex h-9 items-center gap-2 text-xs"><input type="checkbox" checked={p.fromWsjtx} onChange={(e) => change(p.address, { fromWsjtx: e.target.checked })} />Also contacts WSJT-X logged</label>
            <label className="flex h-9 items-center gap-2 text-xs"><input type="checkbox" checked={p.fromContestLog} onChange={(e) => change(p.address, { fromContestLog: e.target.checked })} />Also contacts from N1MM or N3FJP</label>
          </div>
          <p role={p.problem ? "alert" : undefined} className={`mt-1 text-xs ${p.problem ? "text-amber" : "text-muted"}`}>{programNote(p)}</p>
        </div>
      ))}
      <form aria-label="Add a program" className="flex flex-col gap-2 rounded border border-line p-2" onSubmit={(e) => {
        e.preventDefault()
        keep([...view, draft], () => setDraft(NEW_PROGRAM))
      }}>
        <h3 className="font-medium">Add a program</h3>
        <div className="flex flex-wrap items-end gap-3">
          <label className="flex flex-col gap-1 text-xs text-muted">Name
            <input className={`${field} w-40 font-sans`} maxLength={60} value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
          </label>
          <label className="flex flex-col gap-1 text-xs text-muted">Address and port
            <input className={`${field} w-44`} maxLength={60} spellCheck={false} value={draft.address} onChange={(e) => setDraft({ ...draft, address: e.target.value })} />
          </label>
          {choices(draft, (part) => setDraft({ ...draft, ...part }))}
          <Button size="sm" type="submit" disabled={!draft.name.trim() || !draft.address.trim()}>Add</Button>
        </div>
        <p className="text-xs text-muted">Use the port the other program listens on for contacts. Many use UDP 2333 for ADIF. DXKeeper and N3FJP take them over TCP. 127.0.0.1 is this computer. It starts switched off.</p>
      </form>
      {said && <p role={said.ok ? "status" : "alert"} className={`text-xs ${said.ok ? "text-muted" : "text-amber"}`}>{said.text}</p>}
    </div>
  )
}

/** Contacts and the radio from N1MM Logger+ on this computer. */
function FromN1mm({ backend, field }: { backend: Backend; field: string }) {
  const [view, setView] = useState<ContestLogView | null>(null)
  const [port, setPort] = useState("")
  const [problem, setProblem] = useState("")
  useEffect(() => {
    let live = true
    const read = (first: boolean) => backend.contestLog().then((v) => {
      if (!live) return
      setView(v)
      if (first) setPort(String(v.port))
    }, (e) => live && setProblem(String(e)))
    read(true)
    const every = setInterval(() => read(false), 2_000)
    return () => {
      live = false
      clearInterval(every)
    }
  }, [backend])
  if (!view) return null
  const keep = (part: Partial<ContestLogSettings>) =>
    backend.setContestLog({ on: view.on, port: view.port, radio: view.radio, ...part }).then((v) => {
      setView(v)
      setPort(String(v.port))
      setProblem("")
    }, (e) => setProblem(String(e)))
  const bad = problem || (view.on && view.problem)
  return (
    <section aria-label="From N1MM" className="rounded border border-line p-2">
      <div className="flex flex-wrap items-center gap-4">
        <label className="flex items-center gap-2 font-medium">
          <input type="checkbox" role="switch" aria-checked={view.on} checked={view.on} onChange={(e) => keep({ on: e.target.checked })} />
          Take contacts from N1MM Logger+
        </label>
        <label className="flex items-center gap-2 text-xs text-muted">Port
          <input className={`${field} h-8 w-20`} inputMode="numeric" maxLength={5} value={port} onChange={(e) => setPort(e.target.value)} onBlur={() => {
            const n = Number(port)
            if (!Number.isInteger(n) || n < 1024 || n > 65535) setProblem("The port is a number from 1024 to 65535")
            else if (n !== view.port) keep({ port: n })
            else setProblem("")
          }} />
        </label>
        <label className="flex items-center gap-2 text-xs"><input type="checkbox" checked={view.radio} onChange={(e) => keep({ radio: e.target.checked })} />Use its frequency when the station has no radio</label>
      </div>
      <p role={bad ? "alert" : "status"} className={`mt-1 text-xs ${bad ? "text-amber" : "text-muted"}`}>{bad || contestLogNote(view, Date.now())}</p>
      <p className="mt-1 text-xs text-muted">In N1MM: Config, Configure Ports, Broadcast Data. Tick Contacts and Radio, each to 127.0.0.1:{view.port}. A correction there is made here too. A contact deleted there stays here, and you are told.</p>
    </section>
  )
}

/** The radio of another logging program, for the entry line and for spots. */
function HeldRadio({ backend, field }: { backend: Backend; field: string }) {
  const [view, setView] = useState<RadioHolderView | null>(null)
  const [address, setAddress] = useState("")
  const [problem, setProblem] = useState("")
  useEffect(() => {
    let live = true
    const read = (first: boolean) => backend.radioHolder().then((v) => {
      if (!live) return
      setView(v)
      if (first) setAddress(v.address)
    }, (e) => live && setProblem(String(e)))
    read(true)
    const every = setInterval(() => read(false), 2_000)
    return () => {
      live = false
      clearInterval(every)
    }
  }, [backend])
  if (!view) return null
  const keep = (part: Partial<RadioHolderSettings>) =>
    backend.setRadioHolder({ on: view.on, kind: view.kind, address: view.address, tune: view.tune, fill: view.fill, contacts: view.contacts, ...part }).then((v) => {
      setView(v)
      setAddress(v.address)
      setProblem("")
    }, (e) => setProblem(String(e)))
  const box = (label: string, key: "tune" | "fill" | "contacts", disabled = false) => (
    <label className="flex items-center gap-2 text-xs"><input type="checkbox" disabled={disabled} checked={view[key]} onChange={(e) => keep({ [key]: e.target.checked })} />{label}</label>
  )
  const bad = problem || (view.on && view.problem)
  return (
    <section aria-label="Radio of another program" className="rounded border border-line p-2">
      <div className="flex flex-wrap items-center gap-4">
        <label className="flex items-center gap-2 font-medium">
          <input type="checkbox" role="switch" aria-checked={view.on} checked={view.on} onChange={(e) => keep({ on: e.target.checked })} />
          Follow the radio of
        </label>
        <select aria-label="Program that holds the radio" className={`${field} font-sans`} value={view.kind} onChange={(e) => {
          const [kind, , usual] = HOLDERS.find(([k]) => k === e.target.value)!
          void keep({ kind, address: usual })
        }}>
          {HOLDERS.map(([k, label]) => <option key={k} value={k}>{label}</option>)}
        </select>
        <label className="flex items-center gap-2 text-xs text-muted">Address
          <input className={`${field} h-8 w-40`} maxLength={60} spellCheck={false} value={address} onChange={(e) => setAddress(e.target.value)} onBlur={() => address !== view.address && keep({ address })} />
        </label>
      </div>
      <div className="mt-2 flex flex-wrap gap-4">
        {box("Let a spot I pick tune it", "tune")}
        {view.kind === "n3fjp" && box("Put the spot's call in its entry box", "fill", !view.tune)}
        {view.kind === "n3fjp" && box("Store contacts entered there", "contacts")}
      </div>
      <p role={bad ? "alert" : "status"} className={`mt-1 text-xs ${bad ? "text-amber" : "text-muted"}`}>{bad || holderNote(view)}</p>
      <p className="mt-1 text-xs text-muted">
        {view.kind === "n3fjp" ? "In N3FJP: Settings, Application Program Interface, TCP API Enabled. It tells a contact's call, band, mode and time, but no reports." : "In Commander: Config, Net Serv shows the base port. Commander's own is two above it."}
        {" "}Its frequency fills the entry line while the station has no radio.
      </p>
    </section>
  )
}
