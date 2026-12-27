import { Button } from "@fathom/ui"
import { useState } from "react"

import type { Backend, Recovery, Taken } from "./api.ts"
import { recoveryLines } from "./recovery.ts"

/** Make, check or read in a folder from which a spare computer takes over. */
export function RecoveryStick({ backend, countryPath, onTaken }: { backend: Backend; countryPath: string | null; onTaken: (taken: Taken) => void }) {
  const [programs, setPrograms] = useState<string | null>(null)
  const [found, setFound] = useState<{ title: string; what: Recovery } | null>(null)
  const [busy, setBusy] = useState("")
  const [said, setSaid] = useState("")
  const [problem, setProblem] = useState("")
  /** Ask for a folder, then work on it. */
  const run = async (word: string, work: (folder: string) => Promise<void>) => {
    try {
      const folder = await backend.pickFolder()
      if (!folder) return
      setFound(null)
      setSaid("")
      setProblem("")
      setBusy(word)
      await work(folder)
    } catch (e) {
      setProblem(String(e))
    } finally {
      setBusy("")
    }
  }
  const make = () => run("Writing and reading back", async (folder) => setFound({ title: "Made", what: await backend.makeRecovery({ folder, programs, countries: countryPath }) }))
  const check = () => run("Reading", async (folder) => setFound({ title: "Checked", what: await backend.checkRecovery(folder) }))
  const take = () => run("Reading in", async (folder) => {
    const taken = await backend.takeRecovery(folder, !countryPath)
    setSaid(taken.said)
    onTaken(taken)
  })
  const told = found && recoveryLines(found.what)
  return (
    <section aria-labelledby="recovery" className="flex flex-col gap-2 border-t border-line pt-3">
      <h3 id="recovery" className="font-medium">Recovery stick</h3>
      <p className="text-muted">A folder on a USB stick with the whole log, the station, the lists and the installers, for a spare computer. It is not encrypted. Passwords and keys are not on it.</p>
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" variant="outline" disabled={!!busy} onClick={() => void backend.pickFolder().then((folder) => folder && setPrograms(folder), (e) => setProblem(String(e)))}>Installers…</Button>
        <span className="text-xs text-muted [overflow-wrap:anywhere]">{programs ? `From ${programs}` : "Choose the folder you downloaded the Fathom installers to"}</span>
        {programs && <Button size="sm" variant="ghost" disabled={!!busy} onClick={() => setPrograms(null)}>Exclude installers</Button>}
      </div>
      <div className="flex flex-wrap gap-2">
        <Button size="sm" disabled={!!busy} onClick={() => void make()}>Create recovery copy…</Button>
        <Button size="sm" variant="outline" disabled={!!busy} onClick={() => void check()}>Verify recovery copy…</Button>
        <Button size="sm" variant="outline" disabled={!!busy} onClick={() => void take()}>Restore from USB…</Button>
      </div>
      <div role="status">
        {busy && <p>{busy}…</p>}
        {said && <p>{said}</p>}
        {found && told && (
          <>
            <p className={told.good ? "font-medium" : "font-medium text-amber"}>{told.good ? `${found.title}. Every file reads back` : `${found.title}. Look at this before you rely on it`}</p>
            <p className="text-xs text-muted [overflow-wrap:anywhere]">{found.what.folder}</p>
            <ul className="list-disc pl-5">{told.lines.map((line) => <li key={line} className="[overflow-wrap:anywhere]">{line}</li>)}</ul>
            {found.title === "Made" && <p className="text-xs text-muted">Eject the stick, put it into the spare computer and press Check one there.</p>}
          </>
        )}
      </div>
      {problem && <p role="alert" className="text-amber">{problem}</p>}
    </section>
  )
}
