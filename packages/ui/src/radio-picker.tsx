import { useCallback, useEffect, useState } from "react"

import { cn } from "./cn"
import { radioOptions, type RadioChoices } from "./radios.ts"

type Props = {
  /** Asks the station which radios there are, with `ChosenRadio::look`. */
  look: () => Promise<RadioChoices>
  /** Uses this radio from now on, or null for the usual station. */
  choose: (name: string | null) => Promise<void>
  /** The app is sending, so it stays where it is. */
  disabled?: boolean
  className?: string
  /** The look of the app's other fields. */
  field?: string
  onChosen?: (name: string | null) => void
}

const EVERY_MS = 5000

/** Which of several radios the app uses. Nothing while there is only one. */
export function RadioPicker({ look, choose, disabled, className, field, onChosen }: Props) {
  const [choices, setChoices] = useState<RadioChoices | null>(null)
  const [busy, setBusy] = useState(false)
  const [said, setSaid] = useState("")
  const read = useCallback(() => look().then(setChoices, () => {}), [look])
  useEffect(() => {
    void read()
    const timer = setInterval(() => void read(), EVERY_MS)
    return () => clearInterval(timer)
  }, [read])
  const options = radioOptions(choices)
  if (!options.length) return null
  const change = async (name: string) => {
    setBusy(true)
    setSaid("")
    try {
      await choose(name || null)
      onChosen?.(name || null)
    } catch (e) {
      setSaid(String(e))
    }
    await read()
    setBusy(false)
  }
  const problem = said || choices?.problem
  return (
    <div className={cn("flex flex-col gap-1 text-sm", className)}>
      <label className="flex flex-col gap-1">Radio
        <select className={field ?? "rounded-md border border-line bg-panel p-2"} value={choices?.chosen ?? ""} disabled={disabled || busy} onChange={(e) => void change(e.target.value)}>
          {options.map((o) => <option key={o.value} value={o.value} disabled={o.off}>{o.text}</option>)}
        </select>
      </label>
      {problem && <p role="alert" className="text-xs text-amber">{problem}. The app does not switch to another radio by itself.</p>}
    </div>
  )
}
