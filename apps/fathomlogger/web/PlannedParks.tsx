import { useEffect, useState } from "react"

import { planTime } from "./activations.ts"
import type { Backend, ParksView } from "./api.ts"

/** Park visits that activators announced, under way or in the next week. */
export function PlannedParks({ backend }: { backend: Backend }) {
  const [feed, setFeed] = useState<ParksView | null>(null)
  const [find, setFind] = useState("")
  useEffect(() => {
    let live = true
    const read = () => backend.parksFeed().then((f) => live && setFeed(f), () => {})
    read()
    const every = setInterval(read, 15_000)
    return () => {
      live = false
      clearInterval(every)
    }
  }, [backend])
  if (!feed) return null
  const now = Date.now()
  const word = find.trim().toUpperCase()
  const rows = feed.planned.filter((p) => !word || [p.call, p.reference, p.name, p.area].some((t) => t.toUpperCase().includes(word)))
  return (
    <div className="flex min-h-0 flex-col gap-2 text-sm">
      <input aria-label="Find a call, park or area" placeholder="Find a call, park or area" className="h-8 w-64 rounded border border-line bg-panel px-2" value={find} onChange={(e) => setFind(e.target.value)} />
      <div className="max-h-[60vh] overflow-auto">
        <table aria-label="Planned park visits" className="w-full border-collapse text-left text-xs">
          <thead><tr className="border-b border-line text-muted">{["Call", "Park", "Area", "UTC", "Frequencies", "Comment"].map((h) => <th key={h} className="px-2 py-1 font-medium">{h}</th>)}</tr></thead>
          <tbody>
            {rows.map((p) => (
              <tr key={`${p.call} ${p.reference} ${p.startMs}`} className="border-b border-line align-top">
                <td className="px-2 py-1 font-mono font-medium">{p.call}</td>
                <td className="px-2 py-1"><span className="font-mono">{p.reference}</span> {p.name}</td>
                <td className="px-2 py-1">{p.area}</td>
                <td className="whitespace-nowrap px-2 py-1 font-mono">{planTime(p, now)}</td>
                <td className="px-2 py-1">{p.frequencies}</td>
                <td className="px-2 py-1">{p.comment}</td>
              </tr>
            ))}
          </tbody>
        </table>
        {!rows.length && <p className="p-2 text-muted">{feed.planned.length ? "None match." : "No planned visits yet."}</p>}
      </div>
      {feed.problem && <p role="alert" className="text-xs text-amber">{feed.problem}</p>}
      <p className="text-xs text-muted">{feed.fetchedMs ? `The site last answered at ${new Date(feed.fetchedMs).toISOString().slice(11, 16)} UTC. ` : ""}Plans for the next seven days. A plan does not mean the station is on the air.</p>
    </div>
  )
}
