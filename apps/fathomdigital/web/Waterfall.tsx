import { useEffect, useRef, useState, type RefObject } from "react"
import { GlBody, isSoftwareRenderer, paletteWords, probeGpu, type Palette } from "@fathom/waterfall"

import type { Line } from "./api.ts"
import type { Signal } from "./decodes.ts"
import { columns, ticks } from "./raster.ts"

/** Lines kept, so a new size or span can be drawn again. */
const KEEP = 1024

type Body = { resize(width: number, rows: number): void; put(y: number, bytes: Uint8Array, range: [number, number]): void; draw(head: number, words: Uint32Array, id: string): void }

function gpu(canvas: HTMLCanvasElement): Body | null {
  const probe = probeGpu()
  if ("error" in probe || isSoftwareRenderer(probe.renderer)) return null
  const opened = GlBody.open(canvas, true)
  if ("error" in opened) return null
  const body = opened.body
  let range: [number, number] = [0, 1]
  return {
    resize: (width, rows) => body.resize(width, rows),
    put(y, bytes, r) {
      range = r
      body.putRow(y, bytes, r)
    },
    draw(head, words, id) {
      body.setPalette(id, words)
      body.draw(head, range[0], range[1])
    },
  }
}

/** The same bytes, ramp and row order as the GPU. */
function cpu(canvas: HTMLCanvasElement): Body | null {
  const context = canvas.getContext("2d", { alpha: false })
  if (!context) return null
  let rows: (Uint8Array | null)[] = []
  let image = context.createImageData(1, 1)
  return {
    resize(width, count) {
      rows = Array.from({ length: count }, () => null)
      image = context.createImageData(width, count)
    },
    put(y, bytes) {
      rows[y] = bytes
    },
    draw(head, words) {
      const pixels = new Uint32Array(image.data.buffer)
      for (let y = 0; y < rows.length; y++) {
        const row = rows[(head + y) % rows.length]
        const at = y * image.width
        if (row) for (let x = 0; x < image.width; x++) pixels[at + x] = words[row[x]!]!
        else pixels.fill(0xff0c0907, at, at + image.width)
      }
      context.putImageData(image, 0, 0)
    },
  }
}

/** The page hands each new line over here, without a render of React. */
export type Feed = { push(line: Line): void }

export function Waterfall({ feed, palette, topHz, signals, chosen, pinned, passband, locked, onSignal, onPlace, onHover }: {
  feed: RefObject<Feed | null>
  palette: Palette
  topHz: number
  signals: Signal[]
  /** The signal the operator points at or picked. */
  chosen: number | null
  /** The signal whose text alone is shown. */
  pinned: number | null
  /** A click moves nothing. */
  locked: boolean
  /** Where the one signal being read is. */
  passband: { lowHz: number; highHz: number } | null
  onSignal: (signal: Signal) => void
  onPlace: (hz: number) => void
  onHover: (id: number | null) => void
}) {
  const box = useRef<HTMLDivElement>(null)
  const canvas = useRef<HTMLCanvasElement>(null)
  const [width, setWidth] = useState(0)
  const [at, setAt] = useState<number | null>(null)
  const kept = useRef<Line[]>([])
  const look = useRef({ palette, topHz })
  const again = useRef(() => {})

  useEffect(() => {
    const element = canvas.current!
    const body = gpu(element) ?? cpu(element)
    if (!body) return
    let head = 0
    let rows = 0
    let frame = 0
    let words = paletteWords(look.current.palette.colors)
    const draw = () => {
      frame ||= requestAnimationFrame(() => {
        frame = 0
        body.draw(head, words, look.current.palette.id)
      })
    }
    const put = (line: Line) => {
      if (!rows) return
      head = (head + rows - 1) % rows
      body.put(head, columns(line, look.current.topHz, element.width), [line.db_min, line.db_max])
    }
    const rebuild = () => {
      const scale = window.devicePixelRatio || 1
      const { clientWidth, clientHeight } = box.current!
      setWidth(clientWidth)
      element.width = Math.max(1, Math.round(clientWidth * scale))
      element.height = Math.max(1, Math.round(clientHeight * scale))
      rows = Math.min(KEEP, element.height)
      head = 0
      body.resize(element.width, rows)
      words = paletteWords(look.current.palette.colors)
      kept.current.slice(-rows).forEach(put)
      draw()
    }
    again.current = rebuild
    const sizes = new ResizeObserver(rebuild)
    sizes.observe(box.current!)
    feed.current = {
      push(line) {
        kept.current.push(line)
        if (kept.current.length > 2 * KEEP) kept.current = kept.current.slice(-KEEP)
        put(line)
        draw()
      },
    }
    return () => {
      sizes.disconnect()
      cancelAnimationFrame(frame)
      feed.current = null
    }
  }, [feed])

  useEffect(() => {
    look.current = { palette, topHz }
    again.current()
  }, [palette, topHz])

  const x = (hz: number) => `${(100 * hz) / topHz}%`
  return (
    <section aria-label="Waterfall" className="flex min-h-0 min-w-0 flex-1 flex-col">
      <div className="relative h-6 shrink-0 border-b border-line font-mono text-xs text-muted" aria-hidden>
        {ticks(topHz, width || 900).map((hz) => (
          <span key={hz} className="absolute top-1 -translate-x-1/2" style={{ left: x(hz) }}>{hz}</span>
        ))}
        {at !== null && <span className="absolute inset-y-0 -translate-x-1/2 bg-panel px-1 pt-1 text-ink" style={{ left: `clamp(3ch, ${x(at)}, calc(100% - 3ch))` }}>{at}</span>}
      </div>
      <div
        ref={box}
        className={`relative min-h-0 flex-1 overflow-hidden ${locked ? "cursor-default" : "cursor-crosshair"}`}
        onPointerMove={(e) => {
          const box = e.currentTarget.getBoundingClientRect()
          setAt(Math.round(((e.clientX - box.left) / box.width) * topHz))
        }}
        onPointerLeave={() => setAt(null)}
        onClick={(e) => {
          const box = e.currentTarget.getBoundingClientRect()
          if (!locked) onPlace(Math.round(((e.clientX - box.left) / box.width) * topHz))
        }}
      >
        <canvas ref={canvas} className="absolute inset-0 h-full w-full" />
        {at !== null && <div className="pointer-events-none absolute inset-y-0 border-l border-white/50" style={{ left: x(at) }} />}
        {passband && (
          <div className="pointer-events-none absolute inset-y-0 border-x border-amber bg-amber/30" style={{ left: x(passband.lowHz), width: x(passband.highHz - passband.lowHz) }} />
        )}
        {signals.filter((s) => s.centerHz < topHz).map((s) => (
          <button
            key={s.id}
            type="button"
            aria-label={`${s.mode} at ${Math.round(s.centerHz)} hertz`}
            aria-pressed={pinned === s.id}
            className={`absolute top-0 h-5 min-w-2 -translate-x-1/2 border-x border-t-4 border-foam ${chosen === s.id || pinned === s.id ? "bg-foam/40" : ""}`}
            style={{ left: x(s.centerHz), width: x(s.widthHz) }}
            onPointerEnter={() => onHover(s.id)}
            onPointerLeave={() => onHover(null)}
            onClick={(e) => {
              e.stopPropagation()
              onSignal(s)
            }}
          />
        ))}
      </div>
    </section>
  )
}
