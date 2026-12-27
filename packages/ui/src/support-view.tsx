import { useState } from "react"

import { Button } from "./button"
import { redact, type Known } from "./support.ts"

type Props = {
  /** Writes the report, with `reportText`. */
  make: () => string | Promise<string>
  known?: Known
  /** Saves it where the app lets the operator choose. A result of null means that they did not. Without it the browser saves the file. */
  save?: (text: string) => Promise<unknown>
  /** Its file, without the ending. */
  name: string
  disabled?: boolean
}

function download(text: string, name: string) {
  const url = URL.createObjectURL(new Blob([text], { type: "text/plain" }))
  Object.assign(document.createElement("a"), { href: url, download: `${name}.txt` }).click()
  setTimeout(() => URL.revokeObjectURL(url), 10_000)
}

/** Makes a report that the operator can read, change, save and copy. It is never sent. */
export function SupportReport({ make, known, save, name, disabled }: Props) {
  const [report, setReport] = useState<string | null>(null)
  const [said, setSaid] = useState("")
  const attempt = (work: Promise<unknown>, done: string) => work.then((r) => r !== null && setSaid(done), (e) => setSaid(String(e)))
  return (
    <section aria-label="Report for support" className="flex flex-col gap-3 text-sm">
      <h3 className="font-medium">Report for support</h3>
      <p className="text-muted">The report summarizes app settings and errors. Calls, names, grids, addresses, files and accounts are left out. Review the report before sharing. The app does not send it automatically.</p>
      <div>
        <Button size="sm" variant="outline" disabled={disabled} onClick={() => void attempt((async () => setReport(await make()))(), "")}>{report === null ? "Create report" : "Regenerate report"}</Button>
      </div>
      {report !== null && (
        <>
          <textarea aria-label="Report" rows={14} spellCheck={false} className="w-full rounded-md border border-line bg-panel p-2 font-mono text-xs" value={report} onChange={(e) => setReport(e.target.value)} />
          <div className="flex flex-wrap gap-2">
            <Button size="sm" onClick={() => (save ? void attempt(save(report), "Saved") : download(report, name))}>Save…</Button>
            <Button size="sm" variant="outline" onClick={() => void attempt((async () => navigator.clipboard.writeText(report))(), "Copied")}>Copy</Button>
            <Button size="sm" variant="ghost" onClick={() => setReport(redact(report, known))}>Redact personal details</Button>
          </div>
        </>
      )}
      {said && <p role="status" className="text-xs text-muted">{said}</p>}
    </section>
  )
}
