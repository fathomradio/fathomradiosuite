import { useEffect, useRef } from "react"
import type { SnrHistory } from "../snr-history"

type Props = {
  history: SnrHistory
  /** The history's version when last drawn; a change redraws. */
  version: number
  /** Why there is nothing to measure, if so. */
  idle?: string
  onMark: () => void
  onClear: () => void
  onClose: () => void
}

const WIDTH = 288
const HEIGHT = 84

function fmt(db: number | null) {
  return db === null ? "–" : `${db.toFixed(1)}`
}

/** Peak SNR of the tuned passband over the last few minutes, with A/B marks. */
export function SnrChart({ history, version, idle, onMark, onClear, onClose }: Props) {
  const canvasRef = useRef<HTMLCanvasElement>(null)

  useEffect(() => {
    const canvas = canvasRef.current
    if (!canvas) return
    const dpr = window.devicePixelRatio || 1
    canvas.width = WIDTH * dpr
    canvas.height = HEIGHT * dpr
    const ctx = canvas.getContext("2d")
    if (!ctx) return
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
    ctx.clearRect(0, 0, WIDTH, HEIGHT)
    const points = history.points
    const nowSec = points.length ? points[points.length - 1].sec : Math.floor(Date.now() / 1000)
    const fromSec = nowSec - history.seconds + 1
    let top = 30
    for (const point of points) top = Math.max(top, point.db)
    top = Math.ceil((top + 3) / 10) * 10
    const bottom = 0
    const x = (sec: number) => ((sec - fromSec) / Math.max(1, history.seconds - 1)) * (WIDTH - 1)
    const y = (db: number) => HEIGHT - 1 - ((Math.max(bottom, Math.min(top, db)) - bottom) / (top - bottom)) * (HEIGHT - 2)

    // Grid every 10 dB.
    ctx.strokeStyle = "rgba(255,255,255,0.08)"
    ctx.fillStyle = "rgba(255,255,255,0.35)"
    ctx.font = "9px 'IBM Plex Mono', monospace"
    ctx.lineWidth = 1
    for (let db = 10; db < top; db += 10) {
      const gy = Math.round(y(db)) + 0.5
      ctx.beginPath()
      ctx.moveTo(0, gy)
      ctx.lineTo(WIDTH, gy)
      ctx.stroke()
      ctx.fillText(`${db}`, 2, gy - 2)
    }

    // A/B marks.
    ctx.strokeStyle = "rgba(240,162,2,0.7)"
    ctx.fillStyle = "rgba(240,162,2,0.95)"
    for (const mark of history.marks) {
      if (mark.sec < fromSec) continue
      const mx = Math.round(x(mark.sec)) + 0.5
      ctx.beginPath()
      ctx.moveTo(mx, 0)
      ctx.lineTo(mx, HEIGHT)
      ctx.stroke()
      ctx.fillText(mark.label, mx + 2, 10)
    }

    // The trace; a gap of more than two seconds breaks it.
    ctx.strokeStyle = "#5eead4"
    ctx.lineWidth = 1.25
    ctx.beginPath()
    let last = -Infinity
    for (const point of points) {
      if (point.sec < fromSec) continue
      if (point.sec - last > 2) ctx.moveTo(x(point.sec), y(point.db))
      else ctx.lineTo(x(point.sec), y(point.db))
      last = point.sec
    }
    ctx.stroke()
  }, [history, version])

  const stats = history.stats()
  const segments = history.segments().slice(-4)
  return (
    <div
      className="pointer-events-auto absolute bottom-2 right-2 z-20 rounded border border-line bg-abyss/90 p-1.5 font-mono text-[10px] text-ink/80 shadow-lg"
      data-testid="snr-chart"
      onClick={(event) => event.stopPropagation()}
    >
      <div className="mb-1 flex items-center gap-2">
        <span className="font-semibold text-ink">Peak SNR</span>
        <span title="Newest second" data-testid="snr-now">
          now {fmt(stats.now)} dB
        </span>
        <span title="Highest in the last five minutes">max {fmt(stats.peak)}</span>
        <span className="ml-auto flex gap-1">
          <button type="button" className="rounded border border-line px-1 hover:border-amber hover:text-amber" title="Drop a mark (A, B, …) to compare before and after a change" onClick={onMark}>
            Mark
          </button>
          <button type="button" className="rounded border border-line px-1 hover:border-amber hover:text-amber" title="Clear the history and marks" onClick={onClear}>
            Clear
          </button>
          <button type="button" className="rounded border border-line px-1 hover:border-amber hover:text-amber" aria-label="Hide the SNR chart" title="Hide (Settings › Waterfall turns it back on)" onClick={onClose}>
            ×
          </button>
        </span>
      </div>
      <canvas ref={canvasRef} style={{ width: WIDTH, height: HEIGHT }} className="block rounded bg-black/60" aria-label="Peak SNR history of the tuned passband" />
      {idle ? <div className="mt-1 text-muted">{idle}</div> : null}
      {segments.length ? (
        <div className="mt-1 flex flex-wrap gap-x-3" data-testid="snr-segments">
          {segments.map((segment) => (
            <span key={segment.label} title={`Mean and peak since mark ${segment.label}`}>
              <span className="text-amber">{segment.label}</span> {fmt(segment.mean)} avg · {fmt(segment.peak)} max
            </span>
          ))}
        </div>
      ) : null}
    </div>
  )
}
