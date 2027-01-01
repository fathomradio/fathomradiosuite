import { Button } from "@fathom/ui"
import { useState } from "react"

import type { FilesView, LogbookService, LogFile, LogFileAct } from "./api.ts"
import { LOGBOOKS, logFileNote, WHEN } from "./logfiles.ts"

/** Other programs' logs, read beside this one, and the backup of new contacts. */
export function LogFilesPanel({ view, field, onAct, onFetch, onAddFile, onBackup, onChooseFolder, onRestore }: {
  view: FilesView | null
  field: string
  onAct: (file: LogFile, act: LogFileAct) => void
  onFetch: (service: LogbookService) => Promise<void>
  onAddFile: () => void
  onBackup: (on: boolean) => void
  onChooseFolder: () => void
  onRestore: () => void
}) {
  // A name is kept when the box is left, not at every key.
  const [names, setNames] = useState<Record<string, string>>({})
  const [fetching, setFetching] = useState<LogbookService | null>(null)
  const fetchFrom = async (service: LogbookService) => {
    setFetching(service)
    await onFetch(service)
    setFetching(null)
  }
  if (!view) return <p className="text-sm text-muted">Reading…</p>
  return (
    <div className="flex flex-col gap-5 text-sm">
      <section aria-label="Backup">
        <h3 className="mb-1 font-medium">Backup of new contacts</h3>
        <label className="flex items-center gap-2">
          <input type="checkbox" checked={view.backup !== null} onChange={(e) => onBackup(e.target.checked)} />
          Add each new contact to an ADIF file as it is logged
        </label>
        {view.backup && <p className="mt-1 break-all font-mono text-xs">{view.backup}</p>}
        {view.backupProblem && <p role="alert" className="mt-1 text-xs text-amber">{view.backupProblem}</p>}
        <div className="mt-2 flex gap-2">
          <Button size="sm" variant="outline" disabled={!view.backup} onClick={onChooseFolder}>Choose another folder…</Button>
          <Button size="sm" variant="outline" disabled={!view.backup} onClick={onRestore}>Restore missing contacts…</Button>
        </div>
        <p className="mt-1 text-xs text-muted">A card or drive apart from this computer's own disk is safest. The backup holds contacts as they were first logged, without later corrections, and never brings back one you deleted.</p>
      </section>

      <section aria-label="Log files">
        <h3 className="mb-1 font-medium">Logs of other programs</h3>
        <p className="mb-2 text-xs text-muted">Contacts in an open file count as worked in spots, but are not in this log until you add them. The file itself is never changed.</p>
        {view.files.map((f) => {
          const file: LogFile = f
          const keep = (change: Partial<LogFile>) => onAct({ ...file, ...change }, "keep")
          return (
            <div key={f.path} role="group" aria-label={f.name} className="mb-3 rounded border border-line p-2">
              <div className="flex flex-wrap items-center gap-2">
                <input aria-label="Name" className={`${field} w-48 font-sans`} maxLength={60} value={names[f.path] ?? f.name}
                  onChange={(e) => setNames({ ...names, [f.path]: e.target.value })}
                  onBlur={(e) => { if (e.target.value.trim() !== f.name) keep({ name: e.target.value.trim() }) }} />
                <Button size="sm" onClick={() => onAct(file, "load")}>{f.contacts === null ? "Load" : "Open again"}</Button>
                <Button size="sm" variant="outline" disabled={f.contacts === null} onClick={() => onAct(file, "unload")}>Close</Button>
                <Button size="sm" variant="outline" disabled={!f.missing} onClick={() => onAct(file, "add")}>Add to my log</Button>
                {f.service && <Button size="sm" variant="outline" disabled={fetching !== null} onClick={() => f.service && fetchFrom(f.service)}>{fetching === f.service ? "Downloading…" : "Download again"}</Button>}
                <Button size="sm" variant="ghost" onClick={() => onAct(file, "forget")}>{f.service ? "Delete this copy" : "Remove"}</Button>
              </div>
              <p className="mt-1 break-all font-mono text-xs text-muted">{f.path}</p>
              <p className="mt-1 text-xs">{logFileNote(f)}</p>
              {f.problem && <p role="alert" className="mt-1 break-all text-xs text-amber">{f.problem}</p>}
              <div className="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-xs">
                {WHEN.map(([key, label]) => (
                  <label key={key} className="flex items-center gap-1">
                    <input type="checkbox" checked={f[key]} disabled={key === "send" && !f.add} onChange={(e) => keep({ [key]: e.target.checked })} />{label}
                  </label>
                ))}
              </div>
            </div>
          )
        })}
        {view.found.length > 0 && (
          <ul aria-label="Found on this computer" className="mb-2">
            {view.found.map((f) => (
              <li key={f.path} className="flex items-center gap-2 py-0.5">
                <Button size="sm" variant="outline" aria-label={`Use the log of ${f.name}`} onClick={() => onAct(f, "keep")}>Use</Button>
                <span>{f.name}</span>
                <span className="min-w-0 truncate font-mono text-xs text-muted" title={f.path}>{f.path}</span>
              </li>
            ))}
          </ul>
        )}
        <div className="flex flex-wrap gap-2">
          <Button size="sm" variant="outline" onClick={onAddFile}>Choose a file…</Button>
          {LOGBOOKS.filter(([service]) => !view.files.some((f) => f.service === service)).map(([service, name]) => (
            <Button key={service} size="sm" variant="outline" disabled={fetching !== null} onClick={() => fetchFrom(service)}>{fetching === service ? "Downloading…" : `Download my ${name}`}</Button>
          ))}
        </div>
        <p className="mt-2 text-xs text-muted">QRZ and Club Log give the whole logbook with the account saved in Settings. QRZ asks for a subscription. The copy stays on this computer and works offline. A large logbook can take minutes.</p>
      </section>
    </div>
  )
}
