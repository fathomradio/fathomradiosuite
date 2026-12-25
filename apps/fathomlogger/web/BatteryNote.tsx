import { Button } from "@fathom/ui"
import { useState } from "react"

import { BATTERY_KEY, batteryText, NO_BATTERY, readBattery, typedNumber, withReading, type Battery } from "./fieldmode.ts"

/** How long the battery lasts, from what its meter shows and the operator types. */
export function BatteryNote({ field }: { field: string }) {
  const [battery, setBattery] = useState(() => readBattery(localStorage, Date.now()))
  const [reading, setReading] = useState("")
  const keep = (next: Battery) => {
    localStorage.setItem(BATTERY_KEY, JSON.stringify(next))
    setBattery(next)
  }
  const percent = typedNumber(reading)
  const good = percent !== null && percent <= 100
  const number = (kind: "capacity" | "amps", text: string) => {
    const n = typedNumber(text)
    keep({ ...battery, [kind]: n && n <= 10_000 ? n : null })
  }
  return (
    <details>
      <summary className="cursor-pointer" aria-label="Battery">{batteryText(battery, Date.now())}</summary>
      <form
        className="my-1 flex flex-wrap items-end gap-3 font-sans"
        onSubmit={(e) => {
          e.preventDefault()
          if (!good) return
          keep(withReading(battery, percent, Date.now()))
          setReading("")
        }}
      >
        <label className="flex flex-col gap-1">
          Meter shows, percent
          <input inputMode="decimal" className={`${field} w-20`} value={reading} onChange={(e) => setReading(e.target.value)} />
        </label>
        <Button type="submit" size="sm" variant="outline" disabled={!good}>Add</Button>
        <label className="flex flex-col gap-1">
          Capacity, Ah
          <input inputMode="decimal" className={`${field} w-20`} defaultValue={battery.capacity ?? ""} onChange={(e) => number("capacity", e.target.value)} />
        </label>
        <label className="flex flex-col gap-1">
          Average current, A
          <input inputMode="decimal" className={`${field} w-20`} defaultValue={battery.amps ?? ""} onChange={(e) => number("amps", e.target.value)} />
        </label>
        {battery.readings.length > 0 && <Button type="button" size="sm" variant="ghost" onClick={() => keep({ ...NO_BATTERY, capacity: battery.capacity, amps: battery.amps })}>Forget readings</Button>}
      </form>
      <p className="font-sans">Two readings ten minutes apart give the use so far. Until then the capacity and current do. A battery can give out sooner than this, above all in the cold.</p>
    </details>
  )
}
