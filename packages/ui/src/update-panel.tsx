import { useCallback, useEffect, useState } from "react"

import { Button } from "./button"
import { cn } from "./cn"
import { sizeText, updateText, type UpdateRelease, type UpdateView } from "./updates.ts"

type Props = {
  /** What is known now, without asking anyone: `fathom_update::Updates::view`. */
  look: () => Promise<UpdateView>
  /** Ask GitHub now. */
  check: () => Promise<UpdateView>
  /** Ask once a day, and whether versions made for testing count. */
  set: (on: boolean, test: boolean) => Promise<UpdateView>
  skip: (version: string) => Promise<UpdateView>
  /** Open the page of a version in the operator's browser. */
  open: (page: string) => Promise<void>
  className?: string
}

/** New versions of an app. Nothing is asked until the operator says so, and nothing is installed. */
export function UpdatePanel({ look, check, set, skip, open, className }: Props) {
  const [view, setView] = useState<UpdateView | null>(null)
  const [busy, setBusy] = useState(false)
  const [said, setSaid] = useState("")
  const run = useCallback(async (what: () => Promise<UpdateView | void>) => {
    setBusy(true)
    setSaid("")
    try {
      const now = await what()
      if (now) setView(now)
    } catch (e) {
      setSaid(e instanceof Error ? e.message : String(e))
    } finally {
      setBusy(false)
    }
  }, [])
  useEffect(() => {
    look().then(setView, () => {})
  }, [look])
  if (!view) return null
  const page = (release: UpdateRelease) => (
    <Button size="sm" variant="outline" disabled={busy} onClick={() => void run(() => open(release.page))}>
      View release {release.version}
    </Button>
  )
  return (
    <section aria-label="New versions" className={cn("flex flex-col items-start gap-2 text-sm", className)}>
      <label className="flex items-center gap-2">
        <input type="checkbox" checked={view.on} disabled={busy} onChange={(e) => void run(() => set(e.target.checked, view.test))} />
        Look for a new version once a day
      </label>
      <label className="flex items-center gap-2">
        <input type="checkbox" checked={view.test} disabled={busy} onChange={(e) => void run(() => set(view.on, e.target.checked))} />
        Versions made for testing, too
      </label>
      <p className="text-xs text-muted">This asks github.com for the list of versions. Nothing is downloaded or installed until you do it.</p>
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" variant="outline" disabled={busy} onClick={() => void run(check)}>Check for updates</Button>
        <span role="status" className={view.problem || said ? "text-amber" : "text-muted"}>{said || updateText(view)}</span>
      </div>
      {view.newer && (
        <div className="flex flex-col items-start gap-2 rounded border border-line p-3">
          {view.newer.notes && <p className="max-h-40 w-full overflow-auto whitespace-pre-wrap text-xs">{view.newer.notes}</p>}
          <ul className="text-xs text-muted">
            {view.newer.files.map((f) => (
              <li key={f.name}>
                <span className="font-mono">{f.name}</span>, {sizeText(f.size)}
                {f.sha256 && <span className="block break-all">SHA-256 <span className="font-mono">{f.sha256}</span></span>}
              </li>
            ))}
          </ul>
          <div className="flex flex-wrap gap-2">
            {page(view.newer)}
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => void run(() => skip(view.newer!.version))}>Skip this version</Button>
          </div>
        </div>
      )}
      {view.older.length > 0 && (
        <details>
          <summary>Go back to an older version</summary>
          <div className="flex flex-wrap gap-2 py-2">{view.older.map((r) => <span key={r.version}>{page(r)}</span>)}</div>
        </details>
      )}
    </section>
  )
}
