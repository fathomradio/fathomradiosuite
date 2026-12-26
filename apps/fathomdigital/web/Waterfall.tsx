import { useEffect, useRef, useState, type RefObject } from "react"
import { GlBody, isSoftwareRenderer, paletteWords, probeGpu, type BandMarker, type Palette } from "@fathom/waterfall"

import { BandMarkerLayer } from "@fathom/waterfall/layers"

import type { Line, StationEvent } from "./api.ts"
import type { Signal } from "./decodes.ts"
import { eventText, isBad } from "./events.ts"
import { columns, guides, limited, Pace, smoothColumns, ticks, airText, airTicks, onAir, type Air } from "./raster.ts"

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

export const LOG_HINT = "Double-click opens it in FathomLogger for review."

/** How the lines are drawn. */
export type Look = { palette: Palette; topHz: number; speed: number; floorDb: number; spanDb: number; smooth: boolean; guideS: number; lowHz: number; dim: boolean }

/** The logger's stations over a waterfall. */
export type Marked = { markers: BandMarker[]; air: Air; now: number; onLog: (marker: BandMarker) => void }

/** The page hands each new line over here, without a render of React. */
export type Feed = { push(line: Line, atMs: number | null): void }

/** A line that was drawn, and when it was heard. */
export type Kept = { line: Line; atMs: number | null }

export function Waterfall({ feed, kept, look: { palette, topHz, speed, floorDb, spanDb, smooth, guideS, lowHz, dim }, signals, tones, chosen, pinned, passband, locked, air, onTune, onSignal, onPlace, onHover, events, onEventsClose, marked }: {
  feed: RefObject<Feed | null>
  /** What was drawn, kept by the page for when the waterfall moves. */
  kept: RefObject<Kept[]>
  look: Look
  signals: Signal[]
  /** Tones that say where to tune. */
  tones: { hz: number; name: string }[]
  /** The signal the operator points at or picked. */
  chosen: number | null
  /** The signal whose text alone is shown. */
  pinned: number | null
  /** A click moves nothing. */
  locked: boolean
  /** The scale shows where on the air it is. Null for the scale of the audio. */
  air: Air | null
  /** Moves the radio so that this place comes to the chosen one. Null when nothing can. */
  onTune: ((hz: number) => void) | null
  /** Where the one signal being read is. */
  passband: { lowHz: number; highHz: number } | null
  onSignal: (signal: Signal) => void
  onPlace: (hz: number) => void
  onHover: (id: number | null) => void
  /** What changed at the station, newest first. Empty shows no list. */
  events: StationEvent[]
  onEventsClose: () => void
  /** The stations the logger lists, where on the air this is, and what a double click on one does. Null while the dial is not known. */
  marked: Marked | null
}) {
  const box = useRef<HTMLDivElement>(null)
  const canvas = useRef<HTMLCanvasElement>(null)
  const marks = useRef<HTMLCanvasElement>(null)
  const [width, setWidth] = useState(0)
  const [at, setAt] = useState<number | null>(null)
  /** Where the menu is open, in hertz of the audio. */
  const [menu, setMenu] = useState<number | null>(null)
  const look = useRef<Look>({ palette, topHz, speed, floorDb, spanDb, smooth, guideS, lowHz, dim })
  const again = useRef(() => {})

  useEffect(() => {
    const element = canvas.current!
    const body = gpu(element) ?? cpu(element)
    if (!body) return
    let head = 0
    let rows = 0
    let frame = 0
    const pace = new Pace()
    const colors = () => limited(paletteWords(look.current.palette.colors), look.current.floorDb, look.current.spanDb)
    let words = colors()
    const drawGuides = () => {
      const over = marks.current!
      const context = over.getContext("2d")
      if (!context) return
      context.clearRect(0, 0, over.width, over.height)
      const scale = window.devicePixelRatio || 1
      context.font = `${11 * scale}px monospace`
      const times = kept.current.slice(-rows - 1).reverse().map((k) => k.atMs)
      for (const { row, text } of guides(times, look.current.guideS)) {
        context.fillStyle = "rgb(255 255 255 / 0.35)"
        context.fillRect(0, row, over.width, scale)
        // Readable on any colors.
        context.fillStyle = "rgb(0 0 0 / 0.6)"
        context.fillRect(0, row, context.measureText(text).width + 8 * scale, 15 * scale)
        context.fillStyle = "white"
        context.fillText(text, 4 * scale, row + 11 * scale)
      }
    }
    const draw = () => {
      frame ||= requestAnimationFrame(() => {
        frame = 0
        const { palette, floorDb, spanDb } = look.current
        body.draw(head, words, `${palette.id} ${floorDb} ${spanDb}`)
        drawGuides()
      })
    }
    const put = (line: Line) => {
      if (!rows) return
      head = (head + rows - 1) % rows
      body.put(head, (look.current.smooth ? smoothColumns : columns)(line, look.current.topHz, element.width, look.current.lowHz), [line.db_min, line.db_max])
    }
    const rebuild = () => {
      const scale = window.devicePixelRatio || 1
      const { clientWidth, clientHeight } = box.current!
      setWidth(clientWidth)
      element.width = Math.max(1, Math.round(clientWidth * scale))
      element.height = Math.max(1, Math.round(clientHeight * scale))
      marks.current!.width = element.width
      marks.current!.height = element.height
      rows = Math.min(KEEP, element.height)
      head = 0
      body.resize(element.width, rows)
      words = colors()
      kept.current.slice(-rows).forEach((k) => put(k.line))
      draw()
    }
    again.current = rebuild
    const sizes = new ResizeObserver(rebuild)
    sizes.observe(box.current!)
    feed.current = {
      push(heard, atMs) {
        const shown = pace.push(heard, look.current.speed)
        if (!shown) return
        for (let n = 0; n < shown.times; n++) {
          kept.current.push({ line: shown.line, atMs })
          put(shown.line)
        }
        if (kept.current.length > 2 * KEEP) kept.current = kept.current.slice(-KEEP)
        draw()
      },
    }
    return () => {
      sizes.disconnect()
      cancelAnimationFrame(frame)
      feed.current = null
    }
  }, [feed, kept])

  useEffect(() => {
    look.current = { palette, topHz, speed, floorDb, spanDb, smooth, guideS, lowHz, dim }
    again.current()
  }, [palette, topHz, speed, floorDb, spanDb, smooth, guideS, lowHz])

  const x = (hz: number) => `${(100 * (hz - lowHz)) / (topHz - lowHz)}%`
  const wide = (hz: number) => `${(100 * hz) / (topHz - lowHz)}%`
  const heardAt = (e: { clientX: number; currentTarget: Element }) => {
    const box = e.currentTarget.getBoundingClientRect()
    return Math.round(lowHz + ((e.clientX - box.left) / box.width) * (topHz - lowHz))
  }
  return (
    <section aria-label="Waterfall" className="flex min-h-0 min-w-0 flex-1 flex-col">
      <div className="relative h-6 shrink-0 border-b border-line font-mono text-xs text-muted" aria-hidden>
        {(air ? airTicks(air, topHz, width || 900, lowHz) : ticks(topHz, width || 900, lowHz).map((hz) => ({ hz, text: String(hz) }))).map((mark) => (
          <span key={mark.text} className="absolute top-1 -translate-x-1/2 whitespace-nowrap" style={{ left: `clamp(4ch, ${x(mark.hz)}, calc(100% - 4ch))` }}>{mark.text}</span>
        ))}
        {at !== null && <span className="absolute inset-y-0 -translate-x-1/2 bg-panel px-1 pt-1 whitespace-nowrap text-ink" style={{ left: `clamp(${air ? 6 : 3}ch, ${x(at)}, calc(100% - ${air ? 6 : 3}ch))` }}>{air ? airText(onAir(air, at)) : at}</span>}
      </div>
      <div
        ref={box}
        className={`relative min-h-0 flex-1 overflow-hidden ${locked ? "cursor-default" : "cursor-crosshair"}`}
        onPointerMove={(e) => {
          setAt(heardAt(e))
        }}
        onPointerLeave={() => setAt(null)}
        onContextMenu={(e) => {
          if (!onTune) return
          e.preventDefault()
          setMenu(heardAt(e))
        }}
        onClick={(e) => {
          // The click that closes the menu moves nothing.
          if (menu !== null) return setMenu(null)
          if (!locked) onPlace(heardAt(e))
        }}
      >
        <canvas ref={canvas} className="absolute inset-0 h-full w-full" />
        <canvas ref={marks} className="pointer-events-none absolute inset-0 h-full w-full" aria-hidden />
        {dim && passband && (
          <>
            <div className="pointer-events-none absolute inset-y-0 left-0 bg-black/60" style={{ width: `max(0%, ${x(passband.lowHz)})` }} />
            <div className="pointer-events-none absolute inset-y-0 right-0 bg-black/60" style={{ left: `max(0%, ${x(passband.highHz)})` }} />
          </>
        )}
        {at !== null && <div className="pointer-events-none absolute inset-y-0 border-l border-white/50" style={{ left: x(at) }} />}
        {tones.map((t) => (
          <div key={t.name} className="pointer-events-none absolute inset-y-0 border-l border-dashed border-amber" style={{ left: x(t.hz) }}>
            <span className="bg-black/60 px-1 text-xs text-white">{t.name}</span>
          </div>
        ))}
        {passband && (
          <div className="pointer-events-none absolute inset-y-0 border-x border-amber bg-amber/30" style={{ left: x(passband.lowHz), width: wide(passband.highHz - passband.lowHz) }} />
        )}
        {signals.filter((s) => s.centerHz > lowHz && s.centerHz < topHz).map((s) => (
          <button
            key={s.id}
            type="button"
            aria-label={`${s.mode} at ${Math.round(s.centerHz)} hertz`}
            aria-pressed={pinned === s.id}
            className={`absolute top-0 h-5 min-w-2 -translate-x-1/2 border-x border-t-4 border-foam ${chosen === s.id || pinned === s.id ? "bg-foam/40" : ""}`}
            style={{ left: x(s.centerHz), width: wide(s.widthHz) }}
            onPointerEnter={() => onHover(s.id)}
            onPointerLeave={() => onHover(null)}
            onClick={(e) => {
              e.stopPropagation()
              onSignal(s)
            }}
          />
        ))}
        {marked && marked.markers.length > 0 && (
          // The click itself goes on to the waterfall, which chooses the place.
          <BandMarkerLayer markers={marked.markers} now={marked.now} top={24} rows={2} onTune={() => {}} onDouble={marked.onLog} hint={LOG_HINT}
            at={(hz) => (marked.air.side * (hz - marked.air.dialHz) - lowHz) / (topHz - lowHz)} />
        )}
        {events.length > 0 && (
          // The pointer goes through the lines to the waterfall.
          <section aria-label="At the station" className="pointer-events-none absolute right-2 bottom-2 max-w-[min(26rem,90%)] rounded bg-black/70 px-2 py-1 text-xs text-white">
            <button type="button" className="pointer-events-auto float-right ml-2 px-1 underline" onClick={(e) => {
              e.stopPropagation()
              onEventsClose()
            }}>Close</button>
            <ul role="log" aria-label="What changed">
              {events.map((e) => (
                <li key={`${e.at_ms} ${e.kind} ${e.name}`} className={isBad(e) ? "font-bold" : ""}>
                  <span className="font-mono">{new Date(e.at_ms).toISOString().slice(11, 19)}</span> {isBad(e) && "Problem: "}{eventText(e)}
                </li>
              ))}
            </ul>
          </section>
        )}
        {menu !== null && onTune && (
          <div role="menu" aria-label="Waterfall" className="absolute top-8 -translate-x-1/2 border border-line bg-panel text-sm shadow-lg" style={{ left: `clamp(8rem, ${x(menu)}, calc(100% - 8rem))` }} onClick={(e) => e.stopPropagation()} onKeyDown={(e) => e.key === "Escape" && setMenu(null)}>
            <button type="button" role="menuitem" autoFocus className="w-64 px-3 py-2 text-left hover:bg-wash" onClick={() => {
              setMenu(null)
              onTune(menu)
            }}>Tune the radio to bring this to the chosen place</button>
          </div>
        )}
      </div>
    </section>
  )
}
