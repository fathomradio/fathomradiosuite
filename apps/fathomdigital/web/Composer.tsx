import { Fragment, useEffect, useMemo, useRef, useState } from "react"
import { Button, cn } from "@fathom/ui"

import type { Backend, Contest, MacroChange, Macros, Order, ReceivedForm, Turn } from "./api.ts"
import { adifMode, barred, exchanged, exchangeFor, type Sent } from "./contact.ts"
import { utcTime, type Row } from "./decodes.ts"
import { formsIn, type Found } from "./forms.ts"
import { FIELD, Layer } from "./Layer.tsx"
import { wattsText } from "./beacons.ts"
import { CONTESTS, POWERS_DBM, unnamed } from "./settings.ts"

export type Progress = { seconds: number; endsAt: number; through: string } | { startsAt: number } | "asking" | null

const CONTACT = [["call", "Call"], ["report", "Report"], ["name", "Name"], ["grid", "Grid"]] as const

/** The row at the bottom. Text is sent by its Send button, and for other apps of the station while the operator turned that on here. */
export function Composer({ clicked, stationChanges, elsewhere, backend, pictures, whyNot, orderOf, periods, log, follow, onFollow, taking, onTake, progress, now, onSave, onProblem }: {
  /** A call and exchange that were clicked in received text. */
  clicked: { call: string; exchange: string } | null
  /** The station that is picked in another app, to put into an empty contact. */
  elsewhere: { call: string } | null
  /** Settings closed, so the station's details are read again. */
  stationChanges: boolean
  backend: Backend
  /** Pictures have their own panel, so only the saved texts are here. */
  pictures: boolean
  whyNot: (text: string) => string | null
  orderOf: (text: string) => Order | null
  /** For modes with periods: the periods to send in, and a message to start from. */
  periods: { /** For WSPR: the power our message names. */ power: { dbm: number; onDbm: (dbm: number) => void; onWrite: () => void } | null; contest: Contest | null; /** Null in modes without contests. */ onContest: ((contest: Contest | null) => void) | null; /** Null in JS8, whose stations send whenever they like. */ turn: Turn | null; onTurn: (turn: Turn) => void; draft: { to: string; text: string } | null; onCq: () => void; /** One press for a whole contact. Null where there is none. */ carry: { on: boolean; repeat: boolean; words: string; setOn: (on: boolean) => void; setRepeat: (on: boolean) => void; stop: () => void } | null; /** The logger's exchange, for contests that need more than the grid. */ loggers: string } | null
  /** What a contact is logged from. The dial is null while it is not known. */
  log: { rows: Row[]; mode: string; dialHz: number | null; contest: { id: string; exchange: string } | null }
  /** The exchange is the one the logger sends, but in FT8 and FT4. */
  follow: boolean
  onFollow: () => void
  /** Texts of other apps of the station are sent, too. */
  taking: boolean
  onTake: () => void
  progress: Progress
  now: number
  /** Keep a text in a file of the operator's choice. */
  onSave: (text: string, title?: string) => void
  onProblem: (why: string) => void
}) {
  const [text, setText] = useState("")
  const [contact, setContact] = useState<Record<string, string>>({})
  const [macros, setMacros] = useState<Macros>({ station: {}, texts: {} })
  const [copied, setCopied] = useState("")
  const [sent, setSent] = useState<Sent | null>(null)
  const [logged, setLogged] = useState("")
  const [editing, setEditing] = useState(false)
  const [form, setForm] = useState(false)
  /** The form dialog reads one that came in, instead of writing one. */
  const [reading, setReading] = useState(false)
  const forms = useMemo(() => formsIn(log.rows), [log.rows])
  const box = useRef<HTMLTextAreaElement>(null)
  const fail = (e: unknown) => onProblem(String(e))

  useEffect(() => {
    if (stationChanges) backend.macros(null).then(setMacros, (e) => onProblem(String(e)))
  }, [backend, stationChanges])
  useEffect(() => {
    if (!progress) return
    const stop = (e: KeyboardEvent) => {
      if (e.key === "Escape") backend.stopSending().catch(() => {})
    }
    window.addEventListener("keydown", stop)
    return () => window.removeEventListener("keydown", stop)
  }, [backend, progress === null])

  // The text stays in the box until the transmitter was granted.
  const started = progress !== null && progress !== "asking" && "endsAt" in progress
  // A message of a period stays, since it often has to be sent again.
  const keep = periods !== null
  useEffect(() => {
    if (started && !keep) setText("")
  }, [started, keep])
  const draft = periods?.draft
  useEffect(() => {
    if (draft) setText(draft.text)
  }, [draft])

  // Not over anything the operator wrote.
  const filled = useRef("")
  useEffect(() => {
    if (!elsewhere) return
    setContact((old) => {
      const own = (old.call ?? "").trim().toUpperCase()
      if ((own && own !== filled.current) || Object.entries(old).some(([field, v]) => field !== "call" && v.trim())) return old
      filled.current = elsewhere.call
      return { ...old, call: elsewhere.call }
    })
  }, [elsewhere])

  useEffect(() => {
    if (!clicked) return
    filled.current = clicked.call
    setContact((old) => (old.call === clicked.call ? old : { call: clicked.call }))
    setCopied(clicked.exchange)
  }, [clicked])

  const why = whyNot(text)
  const anonymous = why ? null : unnamed(text, macros.station.mycall)
  const send = () => {
    const order = orderOf(text)
    if (!order || progress) return
    backend.send(order).catch(fail)
  }
  const insert = async (name: string) => {
    try {
      const given = follows ? { ...contact, myexchange: exchange } : contact
      const filled = await backend.fillMacro(name, Object.fromEntries(Object.entries(given).filter(([, v]) => v.trim())))
      if (follows && partner && macros.texts[name]?.includes("{myexchange}")) setSent({ call: partner, exchange })
      setText((old) => (old.trim() ? `${old.trimEnd()} ${filled}` : filled))
      box.current?.focus()
    } catch (e) {
      fail(e)
    }
  }
  // The logger's exchange counts, so both programs send the same one.
  const own = macros.station.myexchange ?? ""
  const other = log.contest?.exchange && log.contest.exchange.toUpperCase() !== own.trim().toUpperCase() ? log.contest.exchange : null
  const follows = follow && !periods && !!log.contest?.exchange
  const bar = barred(log.contest?.id ?? "", log.mode)
  const adif = adifMode(log.mode)
  const partner = (periods ? (draft?.to ?? "") : (contact.call ?? "")).replace(/[<>]/g, "").trim().toUpperCase()
  const exchange = exchangeFor(partner, sent, follows ? (log.contest?.exchange ?? "") : "", own)
  const whyNoLog = !partner ? "Choose a station first" : log.dialHz === null ? "The radio's frequency is not known" : null
  // It only fills in the logger's entry line. The operator saves it there.
  const logIt = async () => {
    if (log.dialHz === null || !adif) return
    const heard = exchanged(log.rows, macros.station.mycall ?? "", partner, periods?.contest != null, Date.now())
    const typed = copied.trim().toUpperCase()
    try {
      await backend.draft({
        call: partner, hz: log.dialHz, mode: adif, utcMs: heard.atMs ?? Date.now(),
        grid: periods ? heard.grid : (contact.grid ?? "").trim(), note: periods ? heard.note : "",
        exchangeSent: periods ? heard.sent : typed ? exchange : "", exchangeRcvd: periods ? heard.rcvd : typed,
      })
      setLogged(partner)
      setTimeout(() => setLogged(""), 5_000)
    } catch (e) {
      fail(`Not opened in FathomLogger: ${String(e)}`)
    }
  }
  const left = progress && progress !== "asking" && "endsAt" in progress ? Math.max(0, Math.ceil((progress.endsAt - now) / 1000)) : null
  const wait = progress && progress !== "asking" && "startsAt" in progress ? Math.max(0, Math.ceil((progress.startsAt - now) / 1000)) : null
  const through = progress && progress !== "asking" && "through" in progress ? progress.through : undefined
  return (
    <section aria-label="Transmit" className="flex min-h-14 shrink-0 flex-wrap items-center gap-2 border-t border-line bg-panel px-4 py-1">
      {pictures ? null : periods ? (
        <>
          {periods.power ? (
            <>
              <Button size="sm" variant="ghost" title="Write your callsign, grid square and power" onClick={periods.power.onWrite}>My message</Button>
              <select aria-label="My power" title="The power your message reports. This does not set the radio." className={cn(FIELD, "w-28")} value={periods.power.dbm} onChange={(e) => periods.power?.onDbm(Number(e.target.value))}>
                {POWERS_DBM.map((dbm) => <option key={dbm} value={dbm}>{wattsText(dbm)}</option>)}
              </select>
            </>
          ) : <Button size="sm" variant="ghost" title="Write a CQ, a call to any station" onClick={periods.onCq}>CQ</Button>}
          {periods.turn && <select aria-label="Transmit in" className={cn(FIELD, "w-36")} value={periods.turn} onChange={(e) => periods.onTurn(e.target.value as Turn)}>
            <option value="next">Next period</option>
            <option value="even">Even periods</option>
            <option value="odd">Odd periods</option>
          </select>}
          {periods.onContest && <select
            aria-label="Contest exchange" title="For your own CQ and the answers to it. The answer to another station's contest CQ follows that CQ." className={cn(FIELD, "w-36")}
            value={periods.contest ?? ""} onChange={(e) => periods.onContest?.((e.target.value || null) as Contest | null)}
          >
            <option value="">No contest</option>
            {CONTESTS.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
          </select>}
          {periods.carry && <Button size="sm" variant={periods.carry.on ? "default" : "ghost"} aria-pressed={periods.carry.on} title="Click a message, or press Transmit, and the usual messages go to that one station until the contact is complete or it does not answer 5 times. Esc stops. Always off when the app starts." onClick={() => periods.carry?.setOn(!periods.carry.on)}>One press per contact</Button>}
          {periods.carry?.on && <Button size="sm" variant={periods.carry.repeat ? "default" : "ghost"} aria-pressed={periods.carry.repeat} title="Transmit repeats your CQ until stations answer, at most 20 times. Click the station you want to work, and the CQ goes on after the contact. Stay at the radio." onClick={() => periods.carry?.setRepeat(!periods.carry.repeat)}>Repeat CQ</Button>}
          {periods.loggers && <Button size="sm" variant={follow ? "default" : "ghost"} aria-pressed={follow} title="Replies use the exchange from FathomLogger, which counts up with each contact. A station keeps the one it got." onClick={onFollow}>{follow ? `Exchange ${periods.loggers}` : "Use FathomLogger's exchange"}</Button>}
        </>
      ) : (
      <>
      <select aria-label="Insert a saved message" className={cn(FIELD, "w-36")} value="" onChange={(e) => insert(e.target.value)}>
        <option value="" disabled>Insert message…</option>
        {Object.keys(macros.texts).map((name) => <option key={name} value={name}>{name}</option>)}
      </select>
      {CONTACT.map(([field, label]) => (
        <input
          key={field} aria-label={`Contact: ${label}`} placeholder={label} maxLength={32} className={cn(FIELD, "w-20 font-mono")} value={contact[field] ?? ""}
          onChange={(e) => setContact({ ...contact, [field]: e.target.value })}
        />
      ))}
      <input aria-label="Contact: exchange received" placeholder="Exchange" title="The contest exchange you copied" maxLength={40} className={cn(FIELD, "w-24 font-mono")} value={copied} onChange={(e) => setCopied(e.target.value)} />
      <Button size="sm" variant="ghost" disabled={!copied && !Object.values(contact).some(Boolean)} onClick={() => { setContact({}); setCopied(""); setSent(null) }}>New contact</Button>
      </>
      )}
      {!pictures && adif && <Button size="sm" variant="ghost" disabled={whyNoLog !== null} title={whyNoLog ?? `Open ${partner} in FathomLogger, with the exchange. Check it and save it there.`} onClick={logIt}>{logged ? `${logged} opened` : "Log contact…"}</Button>}
      <Button size="sm" variant="ghost" onClick={() => setEditing(true)}>Edit messages…</Button>
      <Button size="sm" variant={taking ? "default" : "ghost"} aria-pressed={taking} title="Lets FathomLogger's function keys, paired phones and computers transmit through this station, with the current mode and frequency. Always off when the app starts." onClick={onTake}>{taking ? "Stop remote transmitting" : "Allow remote transmitting"}</Button>
      {!pictures && !periods && log.contest?.exchange && <Button size="sm" variant={follow ? "default" : "ghost"} aria-pressed={follow} title="Messages with {myexchange} use the exchange from FathomLogger, which counts up with each contact. A station gets the same one until you press New contact." onClick={onFollow}>{follow ? `Exchange ${exchange}` : "Use FathomLogger's exchange"}</Button>}
      {!pictures && !follows && !(periods?.loggers && follow) && other && <Button size="sm" variant="ghost" title={`FathomLogger uses this exchange. Yours is ${own.trim() || "empty"}.`} onClick={() => backend.macros({ op: "station", field: "myexchange", value: other }).then(setMacros, fail)}>Use exchange {other}</Button>}
      {!pictures && bar && <span role="alert" className="text-xs text-amber">{bar}</span>}
      {!periods && !pictures && <Button size="sm" variant="ghost" title={forms.length ? "ICS 213 general message. Received forms are here too" : "ICS 213 general message"} onClick={() => { setReading(forms.length > 0); setForm(true) }}>{forms.length ? `ICS 213 form… (${forms.length} received)` : "ICS 213 form…"}</Button>}
      {pictures ? <p className="text-xs text-muted">Cards use your callsign and grid square from Settings.</p> : <div className="flex min-w-[min(20rem,100%)] flex-1 items-center gap-2">
      <textarea
        ref={box} rows={1} aria-label="Message to transmit" placeholder={periods?.power ? "Your callsign, grid square and power" : periods?.turn === null ? "N0CALL FN31: your text, or click a message to reply" : periods ? "Click a message to reply to it" : "Message to transmit"} maxLength={2000} spellCheck={false}
        className={cn(FIELD, "min-w-0 flex-1 resize-none py-2 font-mono", text.includes("\n") ? "h-28" : "h-10")} value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
            e.preventDefault()
            send()
          }
        }}
      />
      <span role="status" className={cn("max-w-40 text-xs", progress ? "text-amber" : "text-muted")}>
        {progress === "asking" ? "Waiting for the transmitter…" : wait !== null ? `Starts in ${wait} s` : left !== null ? <span title={through}>Transmitting, {left} s left</span> : why && text.trim() ? why : anonymous ? <span className="text-amber">{anonymous}</span> : ""}
      </span>
      {periods?.carry?.words && <span role="status" className="max-w-56 text-xs">{periods.carry.words}</span>}
      {!progress && periods?.carry?.words && <Button variant="outline" title="Esc" onClick={periods.carry.stop}>Stop</Button>}
      {progress ? (
        <Button variant="outline" title="Esc" onClick={() => { periods?.carry?.stop(); backend.stopSending().catch(fail) }}>{wait === null ? "Stop transmitting" : "Cancel"}</Button>
      ) : (
        <Button disabled={why !== null} title={why ?? (periods?.turn === null ? "Ctrl+Enter. Transmits from the next period on. Long text takes several periods without a break." : periods ? "Ctrl+Enter. Transmits once, in the next matching period." : "Ctrl+Enter")} onClick={send}>Transmit</Button>
      )}
      </div>}
      {form && (
        <Layer title="ICS 213 general message" onClose={() => setForm(false)}>
          <div role="group" aria-label="View" className="flex gap-1">
            <Button size="sm" variant={reading ? "ghost" : "outline"} aria-pressed={!reading} onClick={() => setReading(false)}>Write</Button>
            <Button size="sm" variant={reading ? "outline" : "ghost"} aria-pressed={reading} onClick={() => setReading(true)}>Received forms</Button>
          </div>
          {reading ? <ReadPanel backend={backend} forms={forms} onSave={onSave} /> : <FormPanel backend={backend} from={macros.station.mycall ?? ""} onText={(filled) => { setText(filled); setForm(false) }} />}
        </Layer>
      )}
      {editing && (
        <Layer title="Messages" onClose={() => setEditing(false)}>
          <MessagesPanel macros={macros} onChange={(change) => backend.macros(change).then(setMacros)} />
        </Layer>
      )}
    </section>
  )
}

function MessagesPanel({ macros, onChange }: { macros: Macros; onChange: (change: MacroChange) => Promise<void> }) {
  const [name, setName] = useState("")
  const [text, setText] = useState("")
  const [problem, setProblem] = useState<string | null>(null)
  const change = async (what: MacroChange) => {
    setProblem(null)
    try {
      await onChange(what)
      return true
    } catch (e) {
      setProblem(String(e))
      return false
    }
  }
  return (
    <>
      <section className="flex flex-col gap-2 text-sm">
        <h3 className="font-medium">Contest</h3>
        <label className="flex items-center justify-between gap-2">
          My contest exchange
          <input
            key={macros.station.myexchange} className={cn(FIELD, "w-56 font-mono")} maxLength={32} defaultValue={macros.station.myexchange ?? ""}
            onBlur={(e) => e.target.value.trim() !== (macros.station.myexchange ?? "") && change({ op: "station", field: "myexchange", value: e.target.value })}
          />
        </label>
        <p className="text-xs text-muted">For FT8 and FT4: 2A CT for Field Day, CT or 0012 for a roundup. 007 for European VHF, whose grid needs all six characters. The exchange can also come from FathomLogger, which counts up for you. Otherwise change a serial number after each contact.</p>
        <p className="text-xs text-muted">Your callsign, grid square and name are in Settings, under Station.</p>
      </section>
      <form
        className="flex flex-col gap-2 border-t border-line pt-4 text-sm"
        onSubmit={async (e) => {
          e.preventDefault()
          if (await change({ op: "save", name, text })) {
            setName("")
            setText("")
          }
        }}
      >
        <h3 className="font-medium">{name.trim() in macros.texts ? `Edit ${name.trim()}` : "New message"}</h3>
        <input aria-label="Message name" placeholder="Name" maxLength={32} className={FIELD} value={name} onChange={(e) => setName(e.target.value)} />
        <textarea aria-label="Message text" placeholder="CQ CQ de {mycall} {mycall} k" rows={3} maxLength={1000} spellCheck={false} className={cn(FIELD, "h-auto py-2 font-mono")} value={text} onChange={(e) => setText(e.target.value)} />
        <p className="text-xs text-muted">Fields: {"{mycall} {mygrid} {myname} {myexchange} {call} {grid} {name} {report} {time}"}. Inserting a message puts it in the text box. Nothing is transmitted until you press Transmit.</p>
        <Button type="submit" size="sm" className="self-start" disabled={!name.trim() || !text.trim()}>Save message</Button>
        {problem && <p role="alert" className="text-amber">{problem}</p>}
      </form>
      <ul aria-label="Saved messages" className="flex flex-col gap-2 border-t border-line pt-4 text-sm">
        {!Object.keys(macros.texts).length && <li className="text-muted">No saved messages yet. Write one above.</li>}
        {Object.entries(macros.texts).map(([key, value]) => (
          <li key={key} className="flex items-start gap-2 rounded-md border border-line p-2">
            <span className="min-w-0 flex-1"><span className="block font-medium">{key}</span><span className="block font-mono text-xs break-words text-muted">{value}</span></span>
            <Button size="sm" variant="ghost" onClick={() => { setName(key); setText(value) }}>Edit</Button>
            <Button size="sm" variant="ghost" onClick={() => change({ op: "remove", name: key })}>Remove</Button>
          </li>
        ))}
      </ul>
    </>
  )
}

const FORM = [["incident", "Incident (optional)"], ["to", "To"], ["from", "From"], ["subject", "Subject"], ["date", "Date"], ["time", "Time"], ["approved", "Approved by (optional)"]] as const

/** Shows a form that came in, field by field. It sends nothing. */
function ReadPanel({ backend, forms, onSave }: { backend: Backend; forms: Found[]; onSave: (text: string, title: string) => void }) {
  const [picked, setPicked] = useState(forms[0]?.key ?? null)
  /** The text as the operator changed it. Null follows what was received. */
  const [own, setOwn] = useState<string | null>(null)
  const [read, setRead] = useState<ReceivedForm | null>(null)
  const [problem, setProblem] = useState<string | null>(null)
  const form = forms.find((f) => f.key === picked)
  const text = own ?? form?.text ?? ""
  useEffect(() => {
    if (!text.trim()) {
      setRead(null)
      setProblem(null)
      return
    }
    let old = false
    const show = (got: ReceivedForm | null, why: string | null) => {
      if (old) return
      setRead(got)
      setProblem(why)
    }
    backend.readForm(text).then((got) => show(got, null), (why) => show(null, String(why)))
    return () => { old = true }
  }, [backend, text])
  const words = (n: number) => `${n} ${n === 1 ? "word" : "words"}`
  return (
    <section aria-label="Received form" className="flex flex-col gap-3 text-sm">
      {forms.length > 0 && (
        <select aria-label="Received form" className={FIELD} value={picked ?? ""} onChange={(e) => { setPicked(Number(e.target.value)); setOwn(null) }}>
          {!form && <option value={picked ?? ""} disabled>Choose a form…</option>}
          {forms.map((f) => <option key={f.key} value={f.key}>{utcTime(f.atMs)} UTC, {Math.round(f.hz ?? 0)} Hz{f.whole ? "" : ", incomplete"}</option>)}
        </select>
      )}
      {read && (
        <>
          <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
            {read.fields.map(([label, value]) => <Fragment key={label}><dt className="text-muted">{label[0] + label.slice(1).toLowerCase()}</dt><dd className="min-w-0 font-mono break-words select-text">{value}</dd></Fragment>)}
          </dl>
          <p aria-label="Message" className="rounded-md border border-line p-2 font-mono break-words whitespace-pre-wrap select-text">{read.message}</p>
          {read.expected === null
            ? <p className="text-xs text-muted">{words(read.words)}</p>
            : <p role="alert" className="text-amber">The message has {words(read.words)} and was sent with {read.expected}. Compare it with the text below.</p>}
          <Button size="sm" variant="outline" className="self-start" onClick={() => onSave(text, "ICS 213")}>Save…</Button>
        </>
      )}
      {problem && <p role="alert" className="text-amber">{problem[0]!.toUpperCase() + problem.slice(1)}.</p>}
      <label className="flex flex-col gap-1">
        {forms.length ? "Text as received. You can correct it here." : "No form received yet. You can paste the text of one here."}
        <textarea rows={8} maxLength={20_000} spellCheck={false} className={cn(FIELD, "h-auto py-2 font-mono")} value={text} onChange={(e) => setOwn(e.target.value)} />
      </label>
      {own !== null && form && <Button size="sm" variant="ghost" className="self-start" onClick={() => setOwn(null)}>Restore received text</Button>}
    </section>
  )
}

function FormPanel({ backend, from, onText }: { backend: Backend; from: string; onText: (text: string) => void }) {
  const [fields, setFields] = useState<Record<string, string>>(() => {
    const now = new Date().toISOString()
    return { from, date: now.slice(0, 10), time: `${now.slice(11, 13)}${now.slice(14, 16)}Z` }
  })
  const [problem, setProblem] = useState<string | null>(null)
  const set = (field: string, value: string) => setFields({ ...fields, [field]: value })
  return (
    <form
      className="flex flex-col gap-2 text-sm"
      onSubmit={(e) => {
        e.preventDefault()
        backend.formText(fields).then(onText, (why) => setProblem(String(why)))
      }}
    >
      {FORM.map(([field, label]) => (
        <label key={field} className="flex items-center justify-between gap-2">
          {label}
          <input className={cn(FIELD, "w-56")} maxLength={80} value={fields[field] ?? ""} onChange={(e) => set(field, e.target.value)} />
        </label>
      ))}
      <label className="flex flex-col gap-1">
        Message
        <textarea rows={6} maxLength={1500} className={cn(FIELD, "h-auto py-2 font-mono")} value={fields.message ?? ""} onChange={(e) => set("message", e.target.value)} />
      </label>
      {problem && <p role="alert" className="text-amber">{problem}</p>}
      <Button type="submit" size="sm" className="self-start">Insert into message</Button>
      <p className="text-xs text-muted">Nothing is transmitted until you press Transmit. A form takes minutes in PSK31, so check the time limit in Settings, under Radio.</p>
    </form>
  )
}
