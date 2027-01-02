import { useEffect, useRef, useState } from "react"
import { dialDigits, setDigit, stepDigit } from "../dial-input"

/**
 * The dial as separate digits. Each digit is tuned on its own: the mouse
 * wheel over it, the top or bottom half of it (a tap on a touch screen), or
 * the keyboard (Up/Down step it, Left/Right move between digits, a number key
 * sets it). Rapid steps are gathered and sent once the turning stops.
 * A double-click opens typing and never steps a digit: the second click is
 * ignored and the first click's step is taken back.
 */
export function DigitDial({
  hz,
  onChange,
  onEdit,
  onUnchanged,
  disabled = false,
}: {
  hz: number
  /** The new frequency, after the turning settles. */
  onChange: (hz: number) => void
  /** Double-click: type a frequency instead, starting from `hz` (the dial before the click). */
  onEdit?: (hz: number) => void
  /** The dial did not follow a step (no radio answered), so it is back where it was. */
  onUnchanged?: (asked: number) => void
  disabled?: boolean
}) {
  const [pending, setPending] = useState<number | null>(null)
  const timer = useRef(0)
  const latest = useRef(onChange)
  const unchanged = useRef(onUnchanged)
  useEffect(() => {
    latest.current = onChange
    unchanged.current = onUnchanged
  })
  const revertTimer = useRef(0)
  /** The value before a click's step, so a double-click can take it back. */
  const clickFrom = useRef<{ hz: number; sent: boolean } | null>(null)
  const [notice, setNotice] = useState(false)
  const refs = useRef<(HTMLSpanElement | null)[]>([])
  const pendingRef = useRef<number | null>(null)
  useEffect(() => {
    pendingRef.current = pending
  }, [pending])
  const shown = pending ?? hz
  // The "radio was not tuned" note goes after a few seconds.
  useEffect(() => {
    if (!notice) return
    const id = window.setTimeout(() => setNotice(false), 4000)
    return () => window.clearTimeout(id)
  }, [notice, hz])
  const digits = dialDigits(shown)

  useEffect(
    () => () => {
      window.clearTimeout(timer.current)
      window.clearTimeout(revertTimer.current)
    },
    [],
  )

  // Once the dial reports the value we asked for (or anything else), show it.
  useEffect(() => {
    if (pending !== null && !timer.current && Math.abs(hz - pending) < 1) setPending(null)
  }, [hz, pending])

  function propose(next: number) {
    if (disabled) return
    setPending(next)
    setNotice(false)
    window.clearTimeout(timer.current)
    window.clearTimeout(revertTimer.current)
    timer.current = window.setTimeout(() => {
      timer.current = 0
      if (clickFrom.current) clickFrom.current.sent = true
      latest.current(next)
      // If the dial does not follow (no radio), show the dial again and say so.
      revertTimer.current = window.setTimeout(() => {
        revertTimer.current = 0
        if (pendingRef.current !== next) return
        setPending(null)
        setNotice(true)
        unchanged.current?.(next)
      }, 1500)
    }, 180)
  }

  /** A double-click: drop the first click's step, or send the dial back if it already went. */
  function undoClickStep(): number | null {
    const from = clickFrom.current
    clickFrom.current = null
    if (!from) return null
    window.clearTimeout(revertTimer.current)
    revertTimer.current = 0
    if (timer.current) {
      window.clearTimeout(timer.current)
      timer.current = 0
      setPending(null)
    } else if (from.sent) {
      setPending(null)
      latest.current(from.hz)
    }
    return from.hz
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
      clickFrom.current = null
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
      aria-label="Frequency digits"
      data-testid="digit-dial"
      onDoubleClick={() => {
        const from = undoClickStep()
        onEdit?.(from ?? hz)
      }}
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
              title="Click the upper half to step up, the lower half to step down. Wheel or ↑/↓ also step; double-click to type."
              className={`group relative cursor-ns-resize rounded-sm px-[1px] leading-7 outline-none focus:bg-amber/30 ${small ? "text-base text-ink/75" : ""}`}
              onClick={(event) => {
                // The second click of a double-click opens typing; it is not a step.
                if (event.detail > 1) return
                const rect = event.currentTarget.getBoundingClientRect()
                const up = event.clientY < rect.top + rect.height / 2
                // A tap (detail 0 from the keyboard or 1 from a mouse) is a step.
                clickFrom.current = { hz: shown, sent: false }
                propose(stepDigit(shown, d.place, up ? 1 : -1))
              }}
              onKeyDown={(event) => {
                clickFrom.current = null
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
              {/* The two halves light up under the pointer: the upper steps up, the lower steps down. */}
              <span aria-hidden="true" className="pointer-events-auto absolute inset-x-0 top-0 h-1/2 rounded-t-sm hover:bg-amber/25">
                <span className="absolute -top-2 left-1/2 hidden -translate-x-1/2 text-[8px] leading-none text-amber group-hover:block">▲</span>
              </span>
              <span aria-hidden="true" className="pointer-events-auto absolute inset-x-0 bottom-0 h-1/2 rounded-b-sm hover:bg-amber/25">
                <span className="absolute -bottom-2 left-1/2 hidden -translate-x-1/2 text-[8px] leading-none text-amber group-hover:block">▼</span>
              </span>
              {d.digit}
            </span>
            {dotAfter ? <span className="px-[1px] text-muted">.</span> : null}
          </span>
        )
      })}
      {notice ? (
        <span role="status" className="ml-2 self-center text-xs font-normal text-amber" data-testid="dial-unchanged">
          radio was not tuned
        </span>
      ) : null}
    </span>
  )
}

function placeName(place: number) {
  if (place >= 1e6) return `${place / 1e6} MHz`
  if (place >= 1e3) return `${place / 1e3} kHz`
  return `${place} Hz`
}
