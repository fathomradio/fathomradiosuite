import { Button } from "@fathom/ui"
import type { KeyboardEvent } from "react"

import { BANDS, bandOf } from "./bandmap.ts"
import type { EntryFields } from "./entry.ts"
import { fromBox, onOtherBand, PHONE_MODES, SUBMODES, toBox } from "./phone.ts"

/** The times, band and mode of a pinned contact, all open to correction. */
export function PinnedContact({ line, local, field, problem, onLocal, onLine, onMode, onUnpin, onKeyDown }: {
  line: EntryFields
  /** Show the times in the computer's own zone. */
  local: boolean
  field: string
  problem?: string
  onLocal: (local: boolean) => void
  onLine: (next: EntryFields) => void
  onMode: (mode: string) => void
  onUnpin: () => void
  onKeyDown: (e: KeyboardEvent<HTMLInputElement>) => void
}) {
  const start = line.startMs!
  const end = line.endMs ?? null
  const zone = local ? "local" : "UTC"
  const modes = [...new Set([line.mode, ...PHONE_MODES])].filter(Boolean)
  const submodes = SUBMODES[line.mode] ?? []
  return (
    <div role="group" aria-label="Started phone contact" className="mt-2 flex flex-wrap items-end gap-2 text-xs text-muted">
      <label className="flex flex-col gap-1">Start, {zone}
        <input type="datetime-local" step={1} className={field} value={toBox(start, local)} aria-invalid={problem ? true : undefined} onKeyDown={onKeyDown}
          onChange={(e) => {
            const ms = fromBox(e.target.value, local)
            if (ms !== null) onLine({ ...line, startMs: ms })
          }} />
      </label>
      <Button size="sm" variant="outline" aria-label="Start now" onClick={() => onLine({ ...line, startMs: Date.now() })}>Now</Button>
      <label className="flex flex-col gap-1">End, {zone}
        <input type="datetime-local" step={1} className={field} value={end === null ? "" : toBox(end, local)} onKeyDown={onKeyDown}
          onChange={(e) => onLine({ ...line, endMs: fromBox(e.target.value, local) })} />
      </label>
      <Button size="sm" variant="outline" aria-label="End now" onClick={() => onLine({ ...line, endMs: Date.now() })}>Now</Button>
      <label className="flex flex-col gap-1">Times in
        <select className={field} value={local ? "local" : "utc"} onChange={(e) => onLocal(e.target.value === "local")}>
          <option value="utc">UTC</option>
          <option value="local">Local time</option>
        </select>
      </label>
      <label className="flex flex-col gap-1">Band
        <select className={field} value={bandOf(line.freqHz) ?? line.band ?? ""} onChange={(e) => onLine(onOtherBand(line, e.target.value))}>
          <option value="">—</option>
          {Object.keys(BANDS).map((b) => <option key={b}>{b}</option>)}
        </select>
      </label>
      <label className="flex flex-col gap-1">Mode
        <select className={field} value={line.mode} onChange={(e) => onMode(e.target.value)}>
          {modes.map((m) => <option key={m}>{m}</option>)}
        </select>
      </label>
      {(submodes.length > 0 || line.submode) && (
        <label className="flex flex-col gap-1">Submode
          <select className={field} value={line.submode ?? ""} onChange={(e) => onLine({ ...line, submode: e.target.value || undefined })}>
            <option value="">—</option>
            {[...new Set([...submodes, ...(line.submode ? [line.submode] : [])])].map((s) => <option key={s}>{s}</option>)}
          </select>
        </label>
      )}
      <Button size="sm" variant="ghost" onClick={onUnpin}>Cancel phone contact</Button>
      <p className="w-full" role={problem ? "alert" : undefined}>
        {problem ?? `Logged as ${toBox(start, false).replace("T", " ")} UTC${end === null ? ", ending when you log it" : ` to ${toBox(end, false).slice(toBox(end, false).slice(0, 10) === toBox(start, false).slice(0, 10) ? 11 : 0).replace("T", " ")} UTC`}${line.freqHz === null && line.band ? `, on ${line.band} without a frequency` : ""}`}
      </p>
    </div>
  )
}
