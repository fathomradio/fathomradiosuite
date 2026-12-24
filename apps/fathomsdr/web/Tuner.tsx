import { useRef, useState } from "react"
import { dragged, gripAt, keyTuned, kHz, MODES, passband, type Grip, type Receiver, type View } from "./recording.ts"

type Props = {
  view: View
  centerHz: number
  chosen: Receiver | undefined
  onPick: (offsetHz: number, sample: number) => void
  onTune: (to: Pick<Receiver, "dialHz" | "widthHz">) => void
}

/** Pixels around an edge that take hold of it, and that a click may wander. */
const NEAR = 5
const CLICK = 4

/**
 * The cursor over the waterfall. It keeps its own state, so that moving the
 * mouse draws neither the waterfall nor the list, and a drag reaches the
 * receiver once, when it ends.
 */
export function Tuner({ view, centerHz, chosen, onPick, onTune }: Props) {
  const box = useRef<HTMLDivElement>(null)
  const [at, setAt] = useState<number | null>(null)
  const [drag, setDrag] = useState<{ grip: Grip; from: number; to: number } | null>(null)
  const pressed = useRef<{ x: number; y: number; grip: Grip | null; hz: number; moved: boolean } | null>(null)
  const span = view.high - view.low
  const place = (e: { clientX: number; clientY: number }) => {
    const b = box.current!.getBoundingClientRect()
    return { offset: view.low + ((e.clientX - b.left) / b.width) * span, sample: view.from + ((e.clientY - b.top) / b.height) * (view.to - view.from), near: (NEAR / b.width) * span }
  }
  const x = (hz: number) => ((hz - centerHz - view.low) / span) * 100
  const shown = chosen && drag ? { ...chosen, ...dragged(chosen, drag.grip, drag.from, drag.to) } : null
  const over = chosen && at !== null && !drag ? gripAt(chosen, at, box.current ? (NEAR / box.current.clientWidth) * span : 0) : null
  const grip = drag?.grip ?? over
  // What a click would give: the passband there, as wide as the receiver's.
  const next = at !== null && !drag && !over ? passband({ dialHz: at, widthHz: chosen?.widthHz ?? MODES.am.widthHz, mode: chosen?.mode ?? "am" }) : null
  const band = shown ? passband(shown) : null
  const label = shown ? `${kHz(shown.dialHz)} kHz${drag?.grip === "dial" ? "" : `, ${kHz(shown.widthHz)} kHz wide`}` : at !== null ? `${kHz(Math.round(at / 10) * 10)} kHz` : ""
  const labelAt = shown ? x(drag?.grip === "dial" ? shown.dialHz : drag!.to) : at !== null ? x(at) : 0
  return (
    <div
      ref={box} role="slider" tabIndex={0} aria-label="Tune the selected receiver"
      aria-valuemin={Math.round(centerHz + view.low)} aria-valuemax={Math.round(centerHz + view.high)} aria-valuenow={chosen?.dialHz ?? Math.round(centerHz)}
      aria-valuetext={chosen ? `${kHz(chosen.dialHz)} kHz ${MODES[chosen.mode].name}` : "No receiver is selected"}
      className={`absolute inset-0 touch-none overflow-hidden rounded-md outline-offset-2 ${grip === "dial" ? (drag ? "cursor-grabbing" : "cursor-grab") : grip ? "cursor-ew-resize" : "cursor-crosshair"}`}
      onKeyDown={e => {
        const dialHz = chosen ? keyTuned(chosen, e.key, e.shiftKey) : null
        if (!chosen || dialHz === null) return
        e.preventDefault()
        onTune({ dialHz, widthHz: chosen.widthHz })
      }}
      onPointerDown={e => {
        if (e.button !== 0) return
        const { offset, near } = place(e)
        const hz = centerHz + offset
        pressed.current = { x: e.clientX, y: e.clientY, grip: chosen ? gripAt(chosen, hz, near) : null, hz, moved: false }
        e.currentTarget.setPointerCapture(e.pointerId)
      }}
      onPointerMove={e => {
        const hz = centerHz + place(e).offset
        setAt(hz)
        const p = pressed.current
        if (!p) return
        p.moved ||= Math.hypot(e.clientX - p.x, e.clientY - p.y) > CLICK
        if (p.moved && p.grip) setDrag({ grip: p.grip, from: p.hz, to: hz })
      }}
      onPointerUp={e => {
        const p = pressed.current
        pressed.current = null
        setDrag(null)
        if (!p) return
        const { offset, sample } = place(e)
        if (!p.moved) onPick(offset, sample)
        else if (p.grip && chosen) onTune(dragged(chosen, p.grip, p.hz, centerHz + offset))
      }}
      onPointerCancel={() => { pressed.current = null; setDrag(null) }}
      onPointerLeave={() => { if (!pressed.current) setAt(null) }}
    >
      <svg className="pointer-events-none absolute inset-0 h-full w-full" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden>
        {next && <rect x={x(next[0])} width={Math.max(0.15, x(next[1]) - x(next[0]))} height={100} fill="white" fillOpacity={0.12} />}
        {at !== null && !drag && <path d={`M${x(at)} 0V100`} stroke="white" strokeOpacity={0.8} strokeDasharray="3 3" vectorEffect="non-scaling-stroke" />}
        {band && shown && (
          <>
            <rect x={x(band[0])} width={Math.max(0.15, x(band[1]) - x(band[0]))} height={100} fill="white" fillOpacity={0.25} />
            <path d={`M${x(band[0])} 0V100M${x(band[1])} 0V100`} stroke="white" strokeDasharray="3 3" vectorEffect="non-scaling-stroke" />
            <path d={`M${x(shown.dialHz)} 0V100`} stroke="white" strokeWidth={2} vectorEffect="non-scaling-stroke" />
          </>
        )}
      </svg>
      {label && (
        <span className="pointer-events-none absolute bottom-1 bg-black/70 px-1 font-mono text-xs whitespace-nowrap text-white" style={{ left: `${labelAt}%`, transform: `translateX(-${Math.min(100, Math.max(0, labelAt))}%)` }}>{label}</span>
      )}
    </div>
  )
}
