import { useState } from "react"
import { Button, cn } from "@fathom/ui"

import type { Backend, Mail, MailAsk } from "./api.ts"
import { utcTime } from "./decodes.ts"
import { FIELD } from "./Layer.tsx"
import { incomingLine, mailPath, MAX_TEXT, outgoingLine, wantsAnswer, whyNotText } from "./mail.ts"
import { isLocal, type Settings } from "./settings.ts"

export function MailPanel({ backend, view, to: first = "", settings, onSettings }: {
  backend: Backend
  view: Mail
  /** Who a new message is for. */
  to?: string
  settings: Settings
  onSettings: (change: Partial<Settings>) => void
}) {
  const [to, setTo] = useState(first)
  const [text, setText] = useState("")
  const [addr, setAddr] = useState(settings.tnc)
  const [call, setCall] = useState(settings.mailCall)
  const [problem, setProblem] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const ask = async (what: MailAsk) => {
    setProblem(null)
    setBusy(true)
    try {
      await backend.mail(what)
      return true
    } catch (e) {
      setProblem(String(e))
      return false
    } finally {
      setBusy(false)
    }
  }
  const path = mailPath(settings.mailPath)
  const why = whyNotText(text)
  return (
    <>
      <section className="flex flex-col gap-2 text-sm">
        <label className="flex items-center justify-between gap-2">
          My callsign, with SSID
          <input className={cn(FIELD, "w-44 font-mono uppercase")} maxLength={9} value={call} onChange={(e) => setCall(e.target.value)} onBlur={() => onSettings({ mailCall: call.trim().toUpperCase() })} />
        </label>
        <label className="flex items-center justify-between gap-2">
          KISS TNC
          <input
            className={cn(FIELD, "w-44 font-mono")} value={addr} aria-invalid={!isLocal(addr)}
            onChange={(e) => {
              setAddr(e.target.value)
              if (isLocal(e.target.value)) onSettings({ tnc: e.target.value })
            }}
          />
        </label>
        <label className="flex items-center justify-between gap-2">
          Digipeater path
          <input className={cn(FIELD, "w-44 font-mono uppercase")} maxLength={64} value={settings.mailPath} placeholder="Direct" onChange={(e) => onSettings({ mailPath: e.target.value })} />
        </label>
        <label className="flex items-center gap-2">
          <input type="checkbox" checked={settings.mail} onChange={(e) => onSettings({ mail: e.target.checked, mailCall: call.trim().toUpperCase() })} />
          Listen for messages
        </label>
        <p role="status" className={cn("text-xs", settings.mail && view.problem ? "text-amber" : "text-muted")}>
          {view.call ? `Listening as ${view.call}. Nothing is answered automatically.` : settings.mail ? (view.problem ?? "Connecting…") : (view.problem ?? "Not connected. You can write messages now and send them later.")}
        </p>
      </section>
      <form
        className="flex flex-col gap-2 border-t border-line pt-4 text-sm"
        onSubmit={async (e) => {
          e.preventDefault()
          if (await ask({ op: "queue", to, text })) setText("")
        }}
      >
        <h3 className="font-medium">New APRS message</h3>
        <input aria-label="Send to" placeholder="To, with SSID" maxLength={9} className={cn(FIELD, "w-44 font-mono uppercase placeholder:normal-case")} value={to} onChange={(e) => setTo(e.target.value)} />
        <input aria-label="Message" placeholder={`Message, up to ${MAX_TEXT} characters`} className={cn(FIELD, "font-mono")} value={text} onChange={(e) => setText(e.target.value)} />
        <div className="flex items-center gap-2">
          <Button type="submit" size="sm" variant="outline" disabled={busy || !to.trim() || why !== null}>Add to outbox</Button>
          <span className="text-xs text-muted">{text.trim() && why ? why : "Goes to the outbox, not on the air yet. Anyone can read APRS messages."}</span>
        </div>
      </form>
      {problem && <p role="alert" className="text-sm text-amber">{problem}</p>}
      <section aria-label="Outbox" className="flex flex-col gap-2 border-t border-line pt-4 text-sm">
        <h3 className="font-medium">Outbox</h3>
        {!view.outbox.length && <p className="text-muted">No messages.</p>}
        <ul className="flex flex-col gap-2">
          {view.outbox.toReversed().map((m) => (
            <li key={`${m.number} ${m.to}`} className="flex flex-col gap-1 rounded-md border border-line p-2">
              <span className="text-xs text-muted">To {m.to}{m.transmissions > 1 ? ` · transmitted ${m.transmissions} times` : ""}</span>
              <span className="font-mono break-words">{m.text}</span>
              <span className={cn("text-xs", m.state === "acknowledged" ? "text-foam" : m.state === "failed" || m.state === "expired" ? "text-amber" : "text-muted")}>{outgoingLine(m)}</span>
              <div className="flex gap-1">
                {m.state !== "acknowledged" && (
                  <Button size="sm" variant={m.transmissions ? "outline" : "default"} disabled={!view.call || busy} title="Transmits with the TNC's radio" onClick={() => ask({ op: "send", number: m.number, path })}>
                    {m.transmissions ? "Send again" : "Send"}
                  </Button>
                )}
                <Button size="sm" variant="ghost" disabled={busy} onClick={() => ask({ op: "remove_sent", number: m.number })}>Remove</Button>
              </div>
            </li>
          ))}
        </ul>
      </section>
      <section aria-label="Inbox" className="flex flex-col gap-2 border-t border-line pt-4 text-sm">
        <h3 className="font-medium">Inbox</h3>
        {!view.inbox.length && <p className="text-muted">No messages.</p>}
        <ul className="flex flex-col gap-2">
          {view.inbox.toReversed().map((m) => (
            <li key={m.number} className="flex flex-col gap-1 rounded-md border border-line p-2">
              <span className="text-xs text-muted">From {m.from} · {utcTime(m.last_heard_ms)} UTC</span>
              <span className="font-mono break-words select-text">{m.text}</span>
              <span className={cn("text-xs", wantsAnswer(m) ? "text-amber" : "text-muted")}>{incomingLine(m)}</span>
              <div className="flex gap-1">
                {m.id !== null && (
                  <Button size="sm" variant="outline" disabled={!view.call || busy} title="Transmits with the TNC's radio" onClick={() => ask({ op: "acknowledge", number: m.number, path })}>
                    {m.acknowledged ? "Acknowledge again" : "Acknowledge"}
                  </Button>
                )}
                <Button size="sm" variant="ghost" onClick={() => setTo(m.from)}>Reply</Button>
                <Button size="sm" variant="ghost" disabled={busy} onClick={() => ask({ op: "remove_received", number: m.number })}>Remove</Button>
              </div>
            </li>
          ))}
        </ul>
      </section>
    </>
  )
}
