import { useState } from "react"
import { Button, cn } from "@fathom/ui"

import type { Ask, Backend, Transfer, Transfers } from "./api.ts"
import { aboutLine, canSave, isActive, stateLine, tone } from "./files.ts"
import { FIELD } from "./Layer.tsx"
import { isLocal, type Settings } from "./settings.ts"

export function FilesPanel({ backend, view, settings, onSettings }: {
  backend: Backend
  view: Transfers
  settings: Settings
  onSettings: (change: Partial<Settings>) => void
}) {
  const [to, setTo] = useState("")
  const [file, setFile] = useState<string | null>(null)
  const [resumable, setResumable] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)
  const [addr, setAddr] = useState(settings.modem)
  const ask = async (what: Ask) => {
    setProblem(null)
    try {
      await backend.transfers(what)
      return true
    } catch (e) {
      setProblem(String(e))
      return false
    }
  }
  const busy = view.entries.some(isActive)
  const send = async (what: Ask) => {
    if (await ask(what)) setFile(null)
  }
  return (
    <>
      <section className="flex flex-col gap-2 text-sm">
        <label className="flex items-center gap-2">
          <input type="checkbox" checked={settings.files} onChange={(e) => onSettings({ files: e.target.checked })} />
          Connect to FathomModem and receive files
        </label>
        <label className="flex items-center gap-2 text-muted">
          Address
          <input
            className={cn(FIELD, "w-44 font-mono")}
            value={addr}
            aria-invalid={!isLocal(addr)}
            onChange={(e) => {
              setAddr(e.target.value)
              if (isLocal(e.target.value)) onSettings({ modem: e.target.value })
            }}
          />
        </label>
        <p role="status" className={cn("text-xs", settings.files && view.problem ? "text-amber" : "text-muted")}>
          {view.call ? `Connected as ${view.call}. FathomModem answers stations that call, so stay at the radio.` : settings.files ? (view.problem ?? "Connecting…") : "Not connected. Other stations cannot send you files now."}
        </p>
      </section>

      <form
        className="flex flex-col gap-2 border-t border-line pt-4 text-sm"
        onSubmit={(e) => {
          e.preventDefault()
          if (file) send({ op: "send", to, path: file, resumable })
        }}
      >
        <h3 className="font-medium">Send a file</h3>
        <div className="flex items-center gap-2">
          <Button type="button" variant="outline" size="sm" onClick={async () => setFile((await backend.pickFile()) ?? file)}>Choose file…</Button>
          <span className="truncate text-muted" title={file ?? undefined}>{file ? file.split(/[\\/]/).at(-1) : "No file chosen"}</span>
        </div>
        <label className="flex items-center gap-2">
          To
          <input className={cn(FIELD, "w-32 font-mono uppercase placeholder:normal-case")} value={to} maxLength={15} placeholder="Callsign" onChange={(e) => setTo(e.target.value.trim())} />
        </label>
        <label className="flex items-center gap-2" title="Needs a modem started with --save-sessions on both stations. Uses a draft on-air format.">
          <input type="checkbox" checked={resumable} onChange={(e) => setResumable(e.target.checked)} />
          Allow resuming after an interruption (experimental)
        </label>
        <div className="flex gap-2">
          <Button type="submit" size="sm" disabled={!view.call || busy || !file || !to}>Send</Button>
          <Button type="button" variant="outline" size="sm" disabled={!view.call || busy || !file} onClick={() => file && send({ op: "broadcast", path: file })}>
            Broadcast to everyone
          </Button>
        </div>
        <p className="text-xs text-muted">Sending a file transmits with the modem's radio. Files are not encrypted.</p>
      </form>
      {problem && <p role="alert" className="text-sm text-amber">{problem}</p>}

      <section aria-label="Transfers" className="flex flex-col gap-2 border-t border-line pt-4">
        <h3 className="text-sm font-medium">Transfers</h3>
        {!view.entries.length && <p className="text-sm text-muted">No transfers yet.</p>}
        <ul className="flex flex-col gap-2">
          {view.entries.toReversed().map((t) => <Item key={t.number} t={t} backend={backend} connected={view.call !== null} busy={busy} ask={ask} />)}
        </ul>
      </section>
    </>
  )
}

function Item({ t, backend, connected, busy, ask }: { t: Transfer; backend: Backend; connected: boolean; busy: boolean; ask: (what: Ask) => Promise<boolean> }) {
  const [sure, setSure] = useState(false)
  const color = { good: "text-foam", bad: "text-amber", plain: "text-muted" }[tone(t)]
  return (
    <li className="flex flex-col gap-1 rounded-md border border-line p-2 text-sm">
      <span className="truncate font-mono" title={t.name}>{t.name || "Unnamed"}</span>
      <span className="text-xs text-muted">{aboutLine(t)}</span>
      {isActive(t) && <progress className="h-1 w-full" aria-label="Progress" value={t.size ? t.done : undefined} max={t.size ?? undefined} />}
      <span className={cn("text-xs", color)}>{stateLine(t)}</span>
      {t.saved_to && <span className="truncate text-xs text-muted" title={t.saved_to}>Saved to {t.saved_to}</span>}
      <div className="flex gap-1">
        {isActive(t) && <Button size="sm" variant="outline" disabled={!connected} onClick={() => ask({ op: "pause", number: t.number })}>Stop</Button>}
        {t.can_resume && <Button size="sm" variant="outline" disabled={!connected || busy} onClick={() => ask({ op: "resume", number: t.number })}>Resume transfer</Button>}
        {canSave(t) && (
          <Button size="sm" variant="outline" onClick={async () => {
            const path = await backend.pickSave(t.name)
            if (path) await ask({ op: "save", number: t.number, path })
          }}>Save as…</Button>
        )}
        {!isActive(t) && (
          <Button size="sm" variant="ghost" onClick={() => (t.held && !t.saved_to && !sure ? setSure(true) : ask({ op: "remove", number: t.number }))}>
            {sure ? "Delete a file that is not saved?" : "Remove"}
          </Button>
        )}
      </div>
    </li>
  )
}
