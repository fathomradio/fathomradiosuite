import { useState } from "react"
import { Button, cn } from "@fathom/ui"

import type { Backend, WinlinkAsk, WinlinkEntry, WinlinkView } from "./api.ts"
import { utcTime } from "./decodes.ts"
import { FIELD } from "./Layer.tsx"
import { fileName, isLocal, type Settings } from "./settings.ts"
import { alsoOf, answerTo, degrees, forStation, isWritten, listOf, nameOf, NOTHING, sizeText, stateText, wayOf, whyNotConnect, whyNotWait, type Written } from "./winlink.ts"

/** No callsign is called so. */
const OWN = ""

const day = (ms: number) => new Date(ms).toISOString().slice(0, 10)

export function WinlinkPanel({ backend, view, settings, onSettings, passwords, onPasswords, draft, onDraft: setDraft }: {
  backend: Backend
  view: WinlinkView
  settings: Settings
  onSettings: (change: Partial<Settings>) => void
  /** By callsign. Kept only while the window is open. */
  passwords: Record<string, string>
  onPasswords: (passwords: Record<string, string>) => void
  /** The message being written, which stays when the panel closes. */
  draft: Written
  onDraft: (draft: Written) => void
}) {
  const [place, setPlace] = useState({ lat: "", lon: "", comment: "" })
  const [shown, setShown] = useState<{ number: number; body: string } | null>(null)
  const [tnc, setTnc] = useState(settings.winlinkTnc)
  const [modem, setModem] = useState(settings.modem)
  const [problem, setProblem] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const attempt = async (what: () => Promise<unknown>) => {
    setProblem(null)
    setBusy(true)
    try {
      await what()
      return true
    } catch (e) {
      setProblem(String(e))
      return false
    } finally {
      setBusy(false)
    }
  }
  const ask = (what: WinlinkAsk) => attempt(() => backend.winlink(what))
  const call = settings.winlinkCall.trim().toUpperCase()
  const also = alsoOf(settings)
  const radio = settings.winlinkWay !== "internet"
  const peer = radio && settings.winlinkPeer
  const notWait = whyNotWait(settings)
  const why = whyNotConnect(settings, view)
  const waiting = view.messages.filter((m) => m.state === "waiting").length
  const [lat, lon] = [degrees(place.lat, 90), degrees(place.lon, 180)]
  const { doing } = view

  const row = (m: WinlinkEntry) => {
    const got = m.state === "received"
    return (
      <li key={m.number} className="flex flex-col gap-1 rounded-md border border-line p-2">
        <span className="text-xs break-words text-muted">
          {got ? `From ${nameOf(m.from)}` : `To ${[...m.to, ...m.cc].map(nameOf).join(", ")}`}
          {m.date_ms !== null && ` · ${day(m.date_ms)} ${utcTime(m.date_ms)} UTC`}
        </span>
        <span className={cn("break-words", m.unread && "font-medium")}>{m.subject || "No subject"}</span>
        <span className={cn("text-xs", m.state === "refused" || m.unread ? "text-amber" : "text-muted")}>{stateText(m)}</span>
        {shown?.number === m.number && <pre className="border-t border-line pt-2 font-mono text-xs break-words whitespace-pre-wrap select-text">{shown.body}</pre>}
        {m.files.map((file, index) => (
          <div key={index} className="flex items-center justify-between gap-2 text-xs">
            <span className="min-w-0 truncate">{file.name}, {sizeText(file.size)}</span>
            {got && (
              <Button size="sm" variant="ghost" disabled={busy} onClick={() => attempt(async () => {
                const path = await backend.pickSave(file.name)
                if (path) await backend.winlink({ op: "save", number: m.number, index, path })
              })}>Save</Button>
            )}
          </div>
        ))}
        <div className="flex flex-wrap gap-1">
          <Button size="sm" variant="outline" disabled={busy} aria-expanded={shown?.number === m.number} onClick={() => {
            if (shown?.number === m.number) return setShown(null)
            void attempt(async () => {
              setShown({ number: m.number, body: await backend.winlinkRead(m.number) })
              if (m.unread) await backend.winlink({ op: "seen", number: m.number })
            })
          }}>{shown?.number === m.number ? "Hide" : "Read"}</Button>
          {got && (
            <Button size="sm" variant="ghost" disabled={busy || isWritten(draft)} title={isWritten(draft) ? "Finish or clear the message under New message first" : undefined} onClick={() => attempt(async () => {
              const body = await backend.winlinkRead(m.number)
              setDraft({ ...NOTHING, ...answerTo(m, body) })
            })}>Reply</Button>
          )}
          {m.state === "refused" && <Button size="sm" variant="ghost" disabled={busy} onClick={() => ask({ op: "again", number: m.number })}>Try again</Button>}
          <Button size="sm" variant="ghost" disabled={busy} onClick={() => ask({ op: "remove", number: m.number })}>Remove</Button>
        </div>
      </li>
    )
  }
  const newest = view.messages.toReversed()
  const inbox = newest.filter((m) => m.state === "received")
  const outbox = newest.filter((m) => m.state !== "received")

  return (
    <>
      <section className="flex flex-col gap-2 text-sm">
        <label className="flex items-center justify-between gap-2">
          My callsign
          <input className={cn(FIELD, "w-44 font-mono uppercase")} maxLength={9} value={settings.winlinkCall} onChange={(e) => onSettings({ winlinkCall: e.target.value })} />
        </label>
        <label className="flex items-center justify-between gap-2">
          Winlink password
          <input type="password" autoComplete="off" className={cn(FIELD, "w-44")} value={passwords[OWN] ?? ""} onChange={(e) => onPasswords({ ...passwords, [OWN]: e.target.value })} />
        </label>
        <label className="flex items-center justify-between gap-2">
          Also fetch for
          <input className={cn(FIELD, "w-44 font-mono uppercase placeholder:normal-case")} maxLength={64} placeholder="Other callsigns" title="Other callsigns of yours and tactical addresses, with a comma between them" value={settings.winlinkAlso} onChange={(e) => onSettings({ winlinkAlso: e.target.value })} />
        </label>
        {also.map((name) => (
          <label key={name} className="flex items-center justify-between gap-2">
            <span className="min-w-0 truncate">Password of {name}</span>
            <input type="password" autoComplete="off" placeholder="If it has one" className={cn(FIELD, "w-44")} value={passwords[name] ?? ""} onChange={(e) => onPasswords({ ...passwords, [name]: e.target.value })} />
          </label>
        ))}
        <p className="text-xs text-muted">Passwords of Winlink accounts are not saved and have to be typed again next time.</p>
        <label className="flex items-center justify-between gap-2">
          Connect through
          <select className={cn(FIELD, "w-44")} value={settings.winlinkWay} onChange={(e) => onSettings({ winlinkWay: e.target.value as Settings["winlinkWay"] })}>
            <option value="internet">Internet</option>
            <option value="packet">Packet TNC</option>
            <option value="modem">FathomModem</option>
          </select>
        </label>
        {!radio && (
          <label className="flex items-center gap-2">
            <input type="checkbox" checked={view.internet} disabled={busy} onChange={(e) => void ask({ op: "internet", on: e.target.checked })} />
            Allow Winlink over the internet
          </label>
        )}
        {radio && (
          <label className="flex items-center justify-between gap-2">
            {settings.winlinkPeer ? "Station" : "Gateway"}
            <input className={cn(FIELD, "w-44 font-mono uppercase placeholder:normal-case")} maxLength={9} placeholder="Its callsign" value={settings.winlinkTo} onChange={(e) => onSettings({ winlinkTo: e.target.value })} />
          </label>
        )}
        {radio && (
          <label className="flex items-center gap-2">
            <input type="checkbox" checked={settings.winlinkPeer} onChange={(e) => onSettings({ winlinkPeer: e.target.checked })} />
            This station is not a gateway
          </label>
        )}
        {settings.winlinkWay === "packet" && (
          <>
            <label className="flex items-center justify-between gap-2">
              TNC, AGWPE interface
              <input
                className={cn(FIELD, "w-44 font-mono")} value={tnc} aria-invalid={!isLocal(tnc)}
                onChange={(e) => {
                  setTnc(e.target.value)
                  if (isLocal(e.target.value)) onSettings({ winlinkTnc: e.target.value })
                }}
              />
            </label>
            <label className="flex items-center justify-between gap-2">
              TNC channel
              <select className={cn(FIELD, "w-44")} value={settings.winlinkPort} onChange={(e) => onSettings({ winlinkPort: Number(e.target.value) })}>
                {Array.from({ length: 16 }, (_, n) => <option key={n} value={n}>{n + 1}</option>)}
              </select>
            </label>
            <label className="flex items-center justify-between gap-2">
              Digipeaters
              <input className={cn(FIELD, "w-44 font-mono uppercase placeholder:normal-case")} maxLength={64} placeholder="None" value={settings.winlinkVia} onChange={(e) => onSettings({ winlinkVia: e.target.value })} />
            </label>
          </>
        )}
        {settings.winlinkWay === "modem" && (
          <label className="flex items-center justify-between gap-2">
            FathomModem
            <input
              className={cn(FIELD, "w-44 font-mono")} value={modem} aria-invalid={!isLocal(modem)}
              onChange={(e) => {
                setModem(e.target.value)
                if (isLocal(e.target.value)) onSettings({ modem: e.target.value })
              }}
            />
          </label>
        )}
        <div className="flex items-center gap-2">
          {doing
            ? <Button size="sm" variant="outline" onClick={() => void ask({ op: "stop" })}>Stop</Button>
            : <Button size="sm" disabled={busy || why !== null} title={radio ? "Transmits with the radio" : "Connects once over the internet"} onClick={() => ask({ op: "connect", call, password: passwords[OWN] ?? "", also: also.map((name) => ({ call: name, password: passwords[name] ?? "" })), peer, ...wayOf(settings) })}>Connect</Button>}
          {!doing && radio && (
            <Button size="sm" variant="outline" disabled={busy || notWait !== null} title={notWait ?? "Answers the next station that calls within an hour. The radio will transmit then"} onClick={() => ask({ op: "wait", call, ...wayOf(settings) })}>Wait for a call</Button>
          )}
          <span role="status" className="text-xs text-muted">
            {doing
              ? `${doing.what || "Starting"}${doing.total ? `, ${Math.floor((100 * doing.done) / doing.total)}%` : ""}`
              : why ?? (radio ? `${peer ? `${forStation(view, settings.winlinkTo)} for this station. ` : ""}The radio will transmit several times.` : `${waiting ? `${waiting} to send.` : "Nothing to send."} New messages are fetched.`)}
          </span>
        </div>
        {!doing && view.ended && <p className="text-xs text-muted">Last connection: {view.ended}.</p>}
        {view.problem && <p role="alert" className="text-sm text-amber">{view.problem}</p>}
        <p className="text-xs text-muted">Every message in the outbox goes to the gateway you connect to. A station that is not a gateway, or that calls you, gets only messages addressed to itself alone. Its callsign is not checked. Winlink messages are not encrypted, and by radio anyone can read them.</p>
      </section>

      <form
        className="flex flex-col gap-2 border-t border-line pt-4 text-sm"
        onSubmit={async (e) => {
          e.preventDefault()
          const { subject, body, files } = draft
          if (await ask({ op: "write", call, to: listOf(draft.to), cc: listOf(draft.cc), subject, body, files })) setDraft(NOTHING)
        }}
      >
        <h3 className="font-medium">New message</h3>
        <input aria-label="To" placeholder="To: callsigns or email addresses" className={FIELD} value={draft.to} onChange={(e) => setDraft({ ...draft, to: e.target.value })} />
        <input aria-label="Copy to" placeholder="Copy to" className={FIELD} value={draft.cc} onChange={(e) => setDraft({ ...draft, cc: e.target.value })} />
        <input aria-label="Subject" placeholder="Subject" maxLength={128} className={FIELD} value={draft.subject} onChange={(e) => setDraft({ ...draft, subject: e.target.value })} />
        <textarea aria-label="Text" rows={5} className={cn(FIELD, "h-auto py-2 font-mono")} value={draft.body} onChange={(e) => setDraft({ ...draft, body: e.target.value })} />
        {draft.files.map((path, at) => (
          <div key={`${at} ${path}`} className="flex items-center justify-between gap-2 text-xs">
            <span className="min-w-0 truncate">{fileName(path)}</span>
            <Button type="button" size="sm" variant="ghost" onClick={() => setDraft({ ...draft, files: draft.files.filter((_, n) => n !== at) })}>Remove</Button>
          </div>
        ))}
        <div className="flex items-center gap-2">
          <Button type="submit" size="sm" variant="outline" disabled={busy || !call || !draft.to.trim() || !draft.subject.trim()}>Add to outbox</Button>
          <Button type="button" size="sm" variant="ghost" disabled={busy} onClick={async () => {
            const path = await backend.pickFile()
            if (path) setDraft({ ...draft, files: [...draft.files, path] })
          }}>Attach a file</Button>
          <span className="text-xs text-muted">{call ? "Goes to the outbox. Nothing is sent yet." : "Enter your callsign first."}</span>
        </div>
      </form>

      <details className="border-t border-line pt-4 text-sm">
        <summary className="font-medium">Position report</summary>
        <form
          className="mt-2 flex flex-col gap-2"
          onSubmit={async (e) => {
            e.preventDefault()
            if (lat !== null && lon !== null && await ask({ op: "position", call, lat, lon, comment: place.comment })) setPlace({ lat: "", lon: "", comment: "" })
          }}
        >
          <p className="text-xs text-muted">Winlink can show the position that you type here on its public map. South and west are negative.</p>
          <div className="flex gap-2">
            <input aria-label="Latitude in degrees" placeholder="Latitude" className={cn(FIELD, "w-32 font-mono")} value={place.lat} aria-invalid={place.lat !== "" && lat === null} onChange={(e) => setPlace({ ...place, lat: e.target.value })} />
            <input aria-label="Longitude in degrees" placeholder="Longitude" className={cn(FIELD, "w-32 font-mono")} value={place.lon} aria-invalid={place.lon !== "" && lon === null} onChange={(e) => setPlace({ ...place, lon: e.target.value })} />
          </div>
          <input aria-label="Comment" placeholder="Comment" maxLength={80} className={FIELD} value={place.comment} onChange={(e) => setPlace({ ...place, comment: e.target.value })} />
          <Button type="submit" size="sm" variant="outline" className="self-start" disabled={busy || !call || lat === null || lon === null}>Add to outbox</Button>
        </form>
      </details>

      <section aria-label="Outbox" className="flex flex-col gap-2 border-t border-line pt-4 text-sm">
        <h3 className="font-medium">Outbox</h3>
        {!outbox.length && <p className="text-muted">No messages.</p>}
        <ul className="flex flex-col gap-2">{outbox.map(row)}</ul>
      </section>
      <section aria-label="Inbox" className="flex flex-col gap-2 border-t border-line pt-4 text-sm">
        <h3 className="font-medium">Inbox</h3>
        {!inbox.length && <p className="text-muted">No messages.</p>}
        <ul className="flex flex-col gap-2">{inbox.map(row)}</ul>
      </section>
      {problem && <p role="alert" className="sticky -bottom-4 border-t border-line bg-panel py-3 text-sm text-amber">{problem}</p>}
    </>
  )
}
