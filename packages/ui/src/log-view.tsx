import { useCallback, useEffect, useState } from "react"

import { Button } from "./button"
import { logText, type LogLines } from "./log.ts"
import type { Known } from "./support.ts"

type Props = {
  /** The app's log now: `fathom_applog::view`. Null when it has none. */
  look: () => Promise<LogLines | null>
  /** Opens the folder that holds the app's data and its log. */
  openFolder?: () => Promise<unknown>
  /** What tells this operator or computer. It is taken out of a copy. */
  known?: Known
}

/** The newest lines of the app's log, a clean copy of them, and the folder they are in. */
export function LogView({ look, openFolder, known }: Props) {
  const [log, setLog] = useState<LogLines | null>(null)
  const [said, setSaid] = useState("")
  const read = useCallback(() => look().then(setLog, (e) => setSaid(String(e))), [look])
  useEffect(() => void read(), [read])
  const attempt = (work: Promise<unknown>, done: string) => work.then(() => setSaid(done), (e) => setSaid(String(e)))
  return (
    <section aria-label="Log for diagnosis" className="flex flex-col gap-3 text-sm">
      <h3 className="font-medium">Log for diagnosis</h3>
      <p className="text-muted">What the app met since it started. It stays on this computer. A copy leaves out calls, grids, addresses and files, as far as patterns can tell, so read it before you give it to someone.</p>
      {log?.problem && <p role="alert" className="text-xs text-amber">{log.problem}</p>}
      <pre aria-label="Newest lines" tabIndex={0} className="max-h-64 overflow-auto whitespace-pre-wrap rounded-md border border-line bg-panel p-2 font-mono text-xs [overflow-wrap:anywhere]">{log?.lines.length ? log.lines.join("\n") : "Nothing yet"}</pre>
      <div className="flex flex-wrap gap-2">
        <Button size="sm" variant="outline" disabled={!log?.lines.length} onClick={() => log && void attempt((async () => navigator.clipboard.writeText(logText(log, known)))(), "Copied")}>Copy</Button>
        <Button size="sm" variant="ghost" onClick={() => void read()}>Refresh log</Button>
        {openFolder && <Button size="sm" variant="ghost" onClick={() => void attempt(openFolder(), "")}>Open the data folder</Button>}
      </div>
      {log && <p className="text-xs text-muted">The whole log is <code className="font-mono [overflow-wrap:anywhere]">{log.file}</code></p>}
      {said && <p role="status" className="text-xs text-muted">{said}</p>}
    </section>
  )
}
