import { useEffect, useRef, useState } from "react"
import { dialDigits, setDigit, stepDigit } from "../dial-input"

/**
 * The dial as separate digits. Each digit is tuned on its own: the mouse
 * wheel over it, the top or bottom half of it (a tap on a touch screen), or
 * the keyboard (Up/Down step it, Left/Right move between digits, a number key
 * sets it). Rapid steps are gathered and sent once the turning stops.
 */
export function DigitDial({
  hz,
  onChange,
  onEdit,
  disabled = false,
}: {
  hz: number
  /** The new frequency, after the turning settles. */
  onChange: (hz: number) => void
  /** Double-click: type a frequency instead. */
  onEdit?: () => void
  disabled?: boolean
}) {
  const [pending, setPending] = useState<number | null>(null)
  const timer = useRef(0)
  const latest = useRef(onChange)
  useEffect(() => {
    latest.current = onChange
  })
  const refs = useRef<(HTMLSpanElement | null)[]>([])
  const shown = pending ?? hz
  const digits = dialDigits(shown)

  useEffect(() => () => window.clearTimeout(timer.current), [])

  // Once the dial reports the value we asked for (or anything else), show it.
  useEffect(() => {
    if (pending !== null && !timer.current && Math.abs(hz - pending) < 1) setPending(null)
  }, [hz, pending])

  function propose(next: number) {
    if (disabled) return
    setPending(next)
    window.clearTimeout(timer.current)
    timer.current = window.setTimeout(() => {
      timer.current = 0
      latest.current(next)
      // If the dial does not follow (no radio), stop showing the pending value soon.
      window.setTimeout(() => setPending((value) => (value === next ? null : value)), 1500)
    }, 180)
  }

  // The wheel steps the digit under the pointer. A native listener, so the
  // page does not scroll at the same time.
  const group = useRef<HTMLSpanElement>(null)
  const wheel = useRef<(event: WheelEvent) => void>(() => {})
  useEffect(() => {
    wheel.current = (event: WheelEvent) => {
      const target = (event.target as HTMLElement | null)?.closest<HTMLElement>("[data-place]")
      if (disabled || !target || event.deltaY === 0) return
      event.preventDefault()
      propose(stepDigit(shown, Number(target.dataset.place), event.deltaY < 0 ? 1 : -1))
    }
  })
  useEffect(() => {
    const el = group.current
    if (!el) return
    const onWheel = (event: WheelEvent) => wheel.current(event)
    el.addEventListener("wheel", onWheel, { passive: false })
    return () => el.removeEventListener("wheel", onWheel)
  }, [])
  function focusAt(index: number) {
    refs.current[Math.max(0, Math.min(digits.length - 1, index))]?.focus()
  }

  return (
    <span
      ref={group}
      className="inline-flex select-none items-baseline font-mono text-xl font-semibold text-ink"
      role="group"
      aria-label="Dial digits"
      data-testid="digit-dial"
      onDoubleClick={() => onEdit?.()}
    >
      {digits.map((d, index) => {
        // Group separators after the MHz and kHz digits.
        const dotAfter = d.place === 1e6 || d.place === 1e3
        const small = d.place < 1000
        return (
          <span key={d.place} className="inline-flex items-baseline">
            <span
              ref={(el) => {
                refs.current[index] = el
              }}
              role="spinbutton"
              tabIndex={disabled ? -1 : 0}
              aria-label={`${placeName(d.place)} digit`}
              aria-valuenow={d.digit}
              aria-valuemin={0}
              aria-valuemax={9}
              data-place={d.place}
              className={`relative cursor-ns-resize rounded-sm px-[1px] leading-7 outline-none hover:bg-amber/20 focus:bg-amber/30 ${small ? "text-base text-ink/75" : ""}`}
              onClick={(event) => {
                const rect = event.currentTarget.getBoundingClientRect()
                const up = event.clientY < rect.top + rect.height / 2
                propose(stepDigit(shown, d.place, up ? 1 : -1))
              }}
              onKeyDown={(event) => {
                if (event.key === "ArrowUp" || event.key === "ArrowDown") {
                  event.preventDefault()
                  event.stopPropagation()
                  propose(stepDigit(shown, d.place, event.key === "ArrowUp" ? 1 : -1))
                } else if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
                  event.preventDefault()
                  event.stopPropagation()
                  focusAt(index + (event.key === "ArrowLeft" ? -1 : 1))
                } else if (/^[0-9]$/.test(event.key)) {
                  event.preventDefault()
                  event.stopPropagation()
                  propose(setDigit(shown, d.place, Number(event.key)))
                  focusAt(index + 1)
                } else if (event.key === "Enter" || event.key === "Escape") {
                  event.currentTarget.blur()
                }
              }}
            >
              {d.digit}
            </span>
            {dotAfter ? <span className="px-[1px] text-ink/50">.</span> : null}
          </span>
        )
      })}
    </span>
  )
}

function placeName(place: number) {
  if (place >= 1e6) return `${place / 1e6} MHz`
  if (place >= 1e3) return `${place / 1e3} kHz`
  return `${place} Hz`
}
