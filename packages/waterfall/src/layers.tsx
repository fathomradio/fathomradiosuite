// What every app draws over or beside its waterfall. The styles are inline, so
// an app needs no style sheet for them.
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react"

import { markerWords, ORIGIN_COLOR, originLine, originOf, placeMarkers, standingMark, type BandMarker } from "./markers.ts"
import { IN_USE, type Occupancy } from "./occupancy.ts"

const ROW_PX = 20

type LayerProps = {
  markers: BandMarker[]
  /** The place of a frequency on the air, 0 to 1 from the left, or null out of view. */
  at: (hz: number) => number | null
  now: number
  rows?: number
  /** Pixels from the top, below the labels of the app itself. */
  top?: number
  /** Absent where no radio can be tuned. */
  onTune?: (marker: BandMarker) => void
  /** What a double click does. */
  onDouble?: (marker: BandMarker) => void
  /** What the clicks do, for the tooltip. */
  hint?: string
}

/** The stations the logger lists, over a waterfall that is `position: relative`. */
export function BandMarkerLayer({ markers, at, now, rows = 3, top = 0, onTune, onDouble, hint }: LayerProps) {
  const box = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState(800)
  useLayoutEffect(() => {
    const element = box.current
    if (!element) return
    const measure = () => setWidth(element.clientWidth || 800)
    measure()
    const watch = new ResizeObserver(measure)
    watch.observe(element)
    return () => watch.disconnect()
  }, [])
  const { placed, hidden } = placeMarkers(markers, at, width, rows)
  return (
    <div ref={box} role="group" aria-label="Stations from FathomLogger" style={{ position: "absolute", inset: 0, overflow: "hidden", pointerEvents: "none" }}>
      {placed.map(({ marker, left, row }) => {
        const origin = originOf(marker)
        const color = ORIGIN_COLOR[origin]
        const words = `${markerWords(marker, now)}${hint ? `\n${hint}` : ""}`
        const label: CSSProperties = {
          position: "absolute", top: top + row * ROW_PX, left: 0, transform: "translateX(-50%)", whiteSpace: "nowrap", pointerEvents: "auto",
          border: `1px ${originLine(origin)} ${color}`, borderRadius: 4, padding: "0 5px", background: "rgb(6 14 20 / 0.85)", color,
          font: `${marker.standing === "new" ? 700 : 500} 11px/16px "IBM Plex Mono", monospace`,
          opacity: marker.standing === "dupe" ? 0.55 : 1, textDecoration: marker.standing === "dupe" ? "line-through" : "none", cursor: onTune ? "pointer" : "default",
        }
        const text = `${standingMark(marker)}${marker.call}`
        return (
          <div key={`${marker.call} ${marker.freq_hz} ${marker.mode ?? ""}`} style={{ position: "absolute", left: `${left * 100}%`, top: 0, bottom: 0 }}>
            <div style={{ position: "absolute", top: top + row * ROW_PX + 18, bottom: 0, borderLeft: `1px ${originLine(origin)} ${color}`, opacity: 0.35 }} />
            {onTune
              ? <button type="button" style={label} title={words} aria-label={words} onClick={(e) => { if (e.detail < 2) onTune(marker) }} onDoubleClick={() => onDouble?.(marker)}>{text}</button>
              : <span style={label} title={words}>{text}</span>}
          </div>
        )
      })}
      {hidden > 0 && (
        <span style={{ position: "absolute", right: 4, top: top + rows * ROW_PX, padding: "0 4px", borderRadius: 4, background: "rgb(6 14 20 / 0.85)", color: "#c8d6df", font: '10px/14px "IBM Plex Mono", monospace' }}>
          {hidden} more, zoom in
        </span>
      )}
    </div>
  )
}

type StripProps = {
  occupancy: Occupancy
  /** The frequencies on the air at the left and the right edge. The left may be the higher one. */
  leftHz: number
  rightHz: number
  /** The room a clear stretch needs, in hertz. */
  widthHz: number
  /** Frequencies that others reported in use. */
  taken?: number[]
  onTune?: (hz: number) => void
}

const HEIGHT = 10

/** How much of the time each frequency was in use, with the clear stretches in green. */
export function OccupancyStrip({ occupancy, leftHz, rightHz, widthHz, taken = [], onTune }: StripProps) {
  const canvas = useRef<HTMLCanvasElement>(null)
  const props = useRef({ leftHz, rightHz, widthHz, taken })
  props.current = { leftHz, rightHz, widthHz, taken }
  useEffect(() => {
    const draw = () => {
      const c = canvas.current
      const context = c?.getContext("2d")
      if (!c || !context || !c.clientWidth) return
      const { leftHz, rightHz, widthHz, taken } = props.current
      const [low, high] = [Math.min(leftHz, rightHz), Math.max(leftHz, rightHz)]
      if (!(high > low)) return
      if (c.width !== c.clientWidth) c.width = c.clientWidth
      c.height = HEIGHT
      const x = (hz: number) => ((hz - leftHz) / (rightHz - leftHz)) * c.width
      const shares = occupancy.shares(low, high, c.width)
      if (rightHz < leftHz) shares.reverse()
      shares.forEach((share, i) => {
        if (!share || share < IN_USE) return
        // From a dark red over orange to a light yellow.
        context.fillStyle = `hsl(${Math.round(10 + 45 * share)} 95% ${Math.round(22 + 48 * share)}%)`
        context.fillRect(i, 0, 1, HEIGHT)
      })
      context.fillStyle = "#3ddc84"
      for (const { fromHz, toHz } of occupancy.clear(low, high, widthHz, low, taken)) {
        const [a, b] = [x(fromHz), x(toHz)]
        context.fillRect(Math.min(a, b), HEIGHT - 3, Math.max(1, Math.abs(b - a)), 3)
      }
    }
    draw()
    const timer = setInterval(draw, 1000)
    return () => clearInterval(timer)
  }, [occupancy, leftHz, rightHz, widthHz])
  return (
    <canvas ref={canvas} role="img" height={HEIGHT} style={{ display: "block", width: "100%", height: HEIGHT, background: "#0b1218", cursor: onTune ? "crosshair" : "default" }}
      aria-label="How much of the time each frequency was in use"
      title={`Use of each frequency over about the last 10 minutes: the lighter, the more. Green is clear for ${widthHz} Hz or more, as far as this receiver and the spots tell. Listen and ask before you call.`}
      onClick={(e) => {
        const area = e.currentTarget.getBoundingClientRect()
        onTune?.(leftHz + ((e.clientX - area.left) / (area.width || 1)) * (rightHz - leftHz))
      }} />
  )
}
