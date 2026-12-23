import { Button } from "@fathom/ui"
import { useState } from "react"

import type { Backend, ChaseRow } from "./api.ts"
import { LAST_KEY, chaseRange, chosen, drafts, type Draft } from "./chaser.ts"

/** Choose the days, review every line, save the file to upload. */
export function ChaserPanel({ backend, field }: { backend: Backend; field: string }) {
  const [last, setLast] = useState<number | null>(() => Number(localStorage.getItem(LAST_KEY)) || null)
  const [from, setFrom] = useState("")
  const [to, setTo] = useState("")
  const [rows, setRows] = useState<ChaseRow[] | null>(null)
  const [lines, setLines] = useState<Draft[]>([])
  const [end, setEnd] = useState(0)
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null)
  const change = (id: number, part: Partial<Draft>) => setLines((all) => all.map((l) => (l.id === id ? { ...l, ...part } : l)))
  const list = async () => {
    setSaid(null)
    setRows(null)
    const range = chaseRange(from, to, last, Date.now())
    if (typeof range === "string") return setSaid({ ok: false, text: range })
    try {
      const found = await backend.summitChases(range.from, range.to)
      setRows(found)
      setLines(drafts(found))
      setEnd(range.to)
    } catch (e) {
      setSaid({ ok: false, text: String(e) })
    }
  }
  const save = async () => {
    try {
      const text = await backend.exportChases(chosen(lines))
      if (!text) return
      localStorage.setItem(LAST_KEY, String(end))
      setLast(end)
      setSaid({ ok: true, text })
    } catch (e) {
      setSaid({ ok: false, text: String(e) })
    }
  }
  const count = chosen(lines).length
  return (
    <div className="flex flex-col gap-3 text-sm">
      <p className="text-muted">Contacts with stations on summits, as a file for the chaser upload on the SOTA site. Changes here stay in the file. The log keeps what it has.</p>
      <form
        className="flex flex-wrap items-end gap-3"
        onSubmit={(e) => {
          e.preventDefault()
          void list()
        }}
      >
        <label className="flex flex-col gap-1 text-xs text-muted">
          First day, local time
          <input type="date" className={field} value={from} onChange={(e) => setFrom(e.target.value)} />
        </label>
        <label className="flex flex-col gap-1 text-xs text-muted">
          Last day, local time
          <input type="date" className={field} value={to} onChange={(e) => setTo(e.target.value)} />
        </label>
        <Button type="submit" size="sm">List contacts</Button>
      </form>
      <p className="text-xs text-muted">
        {last ? `Without a first day, it starts where the last file ended: ${new Date(last).toLocaleString()}.` : "Without a first day, it starts at the beginning of the log."} Without a last day, it ends now.
      </p>
      {rows && !rows.length && <p role="status">No contacts with summits in this time.</p>}
      {rows && rows.length > 0 && (
        <>
          <div className="max-h-[50vh] overflow-auto">
            <table aria-label="Summit contacts" className="w-full text-left">
              <thead className="text-xs text-muted">
                <tr>
                  {["Use", "UTC", "Call", "Band", "Mode", "Summit", "Own summit", "Note", ""].map((h) => (
                    <th key={h} className="px-1 font-normal">{h}</th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {rows.map(({ row, again }, i) => {
                  const line = lines[i]
                  const at = `${row.call} ${row.date} ${row.time}`
                  return (
                    <tr key={row.id} className={line.keep ? "" : "opacity-50"}>
                      <td className="px-1"><input type="checkbox" aria-label={`Use ${at}`} checked={line.keep} onChange={(e) => change(row.id, { keep: e.target.checked })} /></td>
                      <td className="whitespace-nowrap px-1 font-mono">{row.date} {row.time}</td>
                      <td className="px-1 font-mono">{row.call}</td>
                      <td className="px-1">{row.band}</td>
                      <td className="px-1">{row.mode}</td>
                      <td className="px-1"><input aria-label={`Summit of ${at}`} className={`${field} w-28`} value={line.summit} onChange={(e) => change(row.id, { summit: e.target.value })} /></td>
                      <td className="px-1"><input aria-label={`Own summit for ${at}`} className={`${field} w-28`} value={line.own} onChange={(e) => change(row.id, { own: e.target.value })} /></td>
                      <td className="px-1"><input aria-label={`Note for ${at}`} className={`${field} w-40`} value={line.note} onChange={(e) => change(row.id, { note: e.target.value })} /></td>
                      <td className="px-1 text-xs text-amber">{again && "this summit, already that day"}</td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
          <Button size="sm" className="self-start" disabled={!count} onClick={() => void save()}>Save {count} of {rows.length}…</Button>
        </>
      )}
      {said && (said.ok ? <p role="status">{said.text}</p> : <p role="alert" className="text-amber">{said.text}</p>)}
    </div>
  )
}
