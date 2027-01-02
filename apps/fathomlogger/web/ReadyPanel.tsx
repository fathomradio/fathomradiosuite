import { Button } from "@fathom/ui"
import { useCallback, useEffect, useState } from "react"

import type { Backend } from "./api.ts"
import type { BusView } from "./bus.ts"
import { readiness, readyLine, type Here, type Mark } from "./ready.ts"
import { RecoveryStick } from "./RecoveryStick.tsx"

const WORDS: Record<Mark, string> = { missing: "Missing", look: "Check", ready: "Ready", extra: "Optional" }

/** What is on this computer for a day without a network. */
type Props = {
  backend: Backend
  bus: BusView
  countries: boolean
  countryPath: string | null
  onCountries: (path: string) => void
  /** A recovery folder was read in. */
  onTaken: () => void
}

export function ReadyPanel({ backend, bus, countries, countryPath, onCountries, onTaken }: Props) {
  const [here, setHere] = useState<Omit<Here, "bus" | "countries"> | null>(null)
  const [problem, setProblem] = useState("")
  const look = useCallback(() => {
    setProblem("")
    Promise.all([backend.info(), backend.logFiles(), backend.lists(), backend.liveView(), backend.syncStatus(), backend.streets()]).then(
      ([info, files, lists, live, targets, streets]) => setHere({ profile: info.profile, files, lists, live, streets: streets.areas, waiting: targets.filter((t) => t.on).reduce((sum, t) => sum + t.waiting, 0) }),
      (e) => setProblem(String(e)),
    )
  }, [backend])
  useEffect(look, [look])
  const items = here && readiness({ ...here, bus, countries }, Date.now())
  return (
    <div className="flex flex-col gap-3 text-sm">
      <p className="text-muted">What this computer has for logging without a network. The list only looks. It fetches and changes nothing.</p>
      {problem && <p role="alert" className="text-amber">{problem}</p>}
      {items && (
        <>
          <p role="status" className="font-medium">{readyLine(items)}</p>
          <table className="w-full text-left">
            <thead className="sr-only"><tr><th>State</th><th>What</th><th>Details</th></tr></thead>
            <tbody>
              {items.map((i) => (
                <tr key={i.name} className="border-t border-line align-top">
                  <td className={`w-24 py-2 ${i.mark === "missing" ? "font-medium text-amber" : i.mark === "look" ? "text-amber" : "text-muted"}`}>{WORDS[i.mark]}</td>
                  <th scope="row" className="w-40 py-2 pr-4 font-medium">{i.name}</th>
                  <td className="py-2 [overflow-wrap:anywhere]">{i.says}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <p className="text-xs text-muted">Before you leave, also read the backup into the spare computer once, and log one contact with the network off.</p>
        </>
      )}
      <Button size="sm" variant="outline" className="self-start" onClick={look}>Run checks again</Button>
      <RecoveryStick backend={backend} countryPath={countryPath} onTaken={(taken) => { if (taken.countries) onCountries(taken.countries); onTaken(); look() }} />
    </div>
  )
}
