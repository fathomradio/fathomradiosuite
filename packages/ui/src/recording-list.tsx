import { useCallback, useEffect, useMemo, useState } from "react"

import { Button } from "./button"
import { fileName, filterRecordings, recordingText, startText, type RecordingEntry } from "./recordings.ts"

type Props = {
  /** The shared list: `fathom_recordings::list`. */
  read: () => Promise<RecordingEntry[]>
  /** Takes an entry out of the list. The file stays. */
  forget?: (id: string) => Promise<unknown>
  /** What this app does with a recording, such as "Play". */
  open?: { name: string; can: (r: RecordingEntry) => boolean; go: (r: RecordingEntry) => void }
}

/** Shown at first. A longer list is one press away. */
const FEW = 50

/** The recordings that the suite's apps made on this computer. */
export function RecordingList({ read, forget, open }: Props) {
  const [all, setAll] = useState<RecordingEntry[] | null>(null)
  const [typed, setTyped] = useState("")
  const [most, setMost] = useState(FEW)
  const [problem, setProblem] = useState("")
  const look = useCallback(
    () =>
      read().then(
        (list) => {
          setAll(list)
          setProblem("")
        },
        (e) => setProblem(String(e)),
      ),
    [read],
  )
  useEffect(() => void look(), [look])
  const shown = useMemo(() => filterRecordings(all ?? [], typed), [all, typed])
  return (
    <section aria-label="Recordings" className="flex flex-col gap-3 text-sm">
      <p className="text-muted">What the Fathom apps recorded on this computer. The files stay where each app keeps them.</p>
      <div className="flex flex-wrap items-end gap-2">
        <label className="flex min-w-48 flex-1 flex-col gap-1">
          <span className="text-xs text-muted">Find</span>
          <input value={typed} onChange={(e) => setTyped(e.target.value)} placeholder="Call, satellite, mode, date" autoComplete="off" spellCheck={false} className="h-9 rounded-md border border-line bg-panel px-2" />
        </label>
        <Button size="sm" variant="ghost" onClick={() => void look()}>Refresh recordings</Button>
      </div>
      {problem && <p role="alert" className="text-xs text-amber">{problem}</p>}
      {all && !shown.length && <p>{all.length ? "None has all of these words." : "Nothing is recorded yet."}</p>}
      <ul className="flex flex-col divide-y divide-line">
        {shown.slice(0, most).map((r) => (
          <li key={r.id} className="flex flex-wrap items-center gap-x-3 gap-y-1 py-2">
            <div className="min-w-0 flex-1">
              <p className="font-medium [overflow-wrap:anywhere]">{r.call || r.note || fileName(r.file)}</p>
              <p className="text-xs text-muted">{startText(r.start_ms)}</p>
              <p className="text-xs text-muted">{recordingText(r)}</p>
              <p className="font-mono text-xs text-muted [overflow-wrap:anywhere]">{r.file}</p>
              {r.bytes === null && <p className="text-xs text-amber">The file cannot be reached now.</p>}
            </div>
            {open?.can(r) && <Button size="sm" variant="outline" disabled={r.bytes === null} aria-label={`${open.name} ${fileName(r.file)}`} onClick={() => open.go(r)}>{open.name}</Button>}
            {forget && <Button size="sm" variant="ghost" aria-label={`Remove ${fileName(r.file)} from the list. Keep the file`} onClick={() => void forget(r.id).then(look, (e) => setProblem(String(e)))}>Remove from list</Button>}
          </li>
        ))}
      </ul>
      {shown.length > most && <Button size="sm" variant="ghost" onClick={() => setMost(most + 10 * FEW)}>Show more of {shown.length}</Button>}
    </section>
  )
}
