import { Button } from "@fathom/ui"

import { rigDial, type BusView } from "./bus.ts"
import { formatFrequency } from "./entry.ts"
import { onDial, radioName, type WaitingLine } from "./two-radios.ts"

/** The entry line of the radio that is not typed on now. */
export function OtherLine({ name, waiting, bus, sends, onChange, onClose }: { name: string; waiting: WaitingLine; bus: BusView; sends: boolean; onChange: () => void; onClose: (() => void) | null }) {
  const line = onDial(waiting.line, bus)
  const facts = [
    formatFrequency(line.freqHz), line.mode, line.call.trim() || "no call yet",
    line.exchangeRcvd.trim() && `received ${line.exchangeRcvd.trim()}`,
    waiting.serial && `number ${waiting.serial.n}`,
    waiting.mode === "run" ? "Run" : waiting.mode === "search" ? "Search" : "",
  ].filter(Boolean)
  return (
    <div role="group" aria-label={`Entry line of ${radioName(name)}`} className="my-1 flex flex-wrap items-center gap-2 rounded-md border border-line px-2 py-1 text-xs">
      <span className="font-medium">{radioName(name)}</span>
      <span className="font-mono text-muted">{facts.join(" · ")}</span>
      {sends && <span className="text-amber">sends</span>}
      {!rigDial(bus) && <span className="text-amber">no frequency</span>}
      <Button size="sm" variant="outline" className="ml-auto h-6" title="Alt+X" onClick={onChange}>Type here</Button>
      {onClose && <Button size="sm" variant="ghost" className="h-6" onClick={onClose}>Remove</Button>}
    </div>
  )
}
