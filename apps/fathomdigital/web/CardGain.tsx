import { useEffect, useRef, useState } from "react"
import type { Backend, InputGain } from "./api.ts"

/** The gain that the sound card has itself. Other programs hear the change too. */
export function CardGain({ backend, device, className }: { backend: Pick<Backend, "cardGain">; device: string | null; className: string }) {
  const [gain, setGain] = useState<InputGain | string | null>(null)
  const [moved, setMoved] = useState<number | null>(null)
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined)
  const input = useRef(device)
  input.current = device
  const ask = (percent: number | null) =>
    backend.cardGain(device, percent).then((g) => g, (e) => String(e)).then((seen) => {
      // An answer about the input that was chosen before is of no use.
      if (input.current !== device) return
      setGain(seen)
      setMoved(null)
    })
  useEffect(() => {
    setGain(null)
    setMoved(null)
    void ask(null)
    // A change that was not carried out yet was meant for the input before.
    return () => clearTimeout(timer.current)
  }, [backend, device])
  if (gain === null) return null
  if (typeof gain === "string") return <p className="text-xs text-muted">Gain of the sound card: {gain}</p>
  return (
    <>
      <label className={className}>Gain of the sound card
        <span className="flex w-56 items-center gap-2">
          <input type="range" aria-label="Gain of the sound card" title={`${gain.control} in this computer’s mixer`} className="min-w-0 flex-1" min={0} max={100} value={moved ?? gain.percent} onChange={(e) => {
            const percent = Number(e.target.value)
            setMoved(percent)
            clearTimeout(timer.current)
            timer.current = setTimeout(() => void ask(percent), 200)
          }} />
          <span className="w-14 text-right font-mono text-xs">{moved === null && gain.db !== null ? `${gain.db.toFixed(1)} dB` : `${moved ?? gain.percent} %`}</span>
        </span>
      </label>
      <p className="text-xs text-muted">Every program that listens to this input hears the change, and it stays when you choose another mode.</p>
    </>
  )
}
