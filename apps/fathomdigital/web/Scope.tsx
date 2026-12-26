import { useEffect, useMemo, useRef, useState } from "react"
import { Button, cn } from "@fathom/ui"
import { paletteWords, type Palette } from "@fathom/waterfall"
import { BandMarkerLayer } from "@fathom/waterfall/layers"

import type { AudioStream, Backend, ScopeLine } from "./api.ts"
import type { Plan, PlanMode, Region } from "./plan.ts"
import { clickAt, hoverText, marksOf, noiseOf, outside, scopeColumns, scopeTicks, SPANS_HZ, viewOf, type View } from "./scope.ts"
import type { Settings } from "./settings.ts"
import { LOG_HINT, type Marked } from "./Waterfall.tsx"

const TRACE = 56
const ROWS = 56
const FIELD = "rounded border border-line bg-panel px-1 py-0.5 text-xs"
/** Decibels from dark to bright, and of the trace's height. */
const SPAN_DB = 50

type Kept = { line: ScopeLine; levels: Uint8Array }

/** The band around the radio, from the I/Q of another program on this computer. The waterfall below does not need it. */
export function Scope({ backend, settings, onSettings, palette, plan, region, mode, dialHz, audioHz, side, onTune, onProblem, marked }: {
  backend: Backend
  settings: Pick<Settings, "scopeName" | "scopeSpanHz" | "scopeAll" | "centerHz">
  onSettings: (change: Partial<Settings>) => void
  palette: Palette
  plan: Plan
  region: Region
  /** The kind of place that the chosen mode uses. */
  mode: PlanMode | null
  dialHz: number | null
  /** How far up the audio is read. */
  audioHz: number
  side: 1 | -1 | null
  /** Null when a click may not move the radio. */
  onTune: ((hz: number, rig: string | null) => void) | null
  onProblem: (why: string) => void
  marked: Omit<Marked, "air"> | null
}) {
  const [streams, setStreams] = useState<AudioStream[]>([])
  const [why, setWhy] = useState<string | null>(null)
  const [heard, setHeard] = useState<Pick<ScopeLine, "center_hz" | "width_hz"> | null>(null)
  const [over, setOver] = useState(false)
  const [at, setAt] = useState<number | null>(null)
  const [width, setWidth] = useState(900)
  const canvas = useRef<HTMLCanvasElement>(null)
  const box = useRef<HTMLDivElement>(null)
  const kept = useRef<Kept[]>([])
  const noise = useRef(0)
  const overAt = useRef(0)
  const draw = useRef(() => {})
  const { scopeName: name, scopeSpanHz: spanHz } = settings

  const look = () => void backend.bandStreams().then(setStreams, (e) => onProblem(String(e)))
  useEffect(look, [backend])
  useEffect(() => {
    kept.current = []
    noise.current = 0
    setHeard(null)
    setWhy(null)
    if (!name) return
    let gone = false
    let off: (() => void) | undefined
    void backend.onScope((seen) => {
      if (gone) return
      if (seen.type === "waiting") {
        setWhy(seen.why)
        setOver(false)
        return
      }
      setWhy(null)
      const levels = Uint8Array.from(atob(seen.levels), (c) => c.charCodeAt(0))
      kept.current = [{ line: seen, levels }, ...kept.current].slice(0, ROWS)
      const now = noiseOf(levels)
      // Follows slowly, so that the colors do not flicker.
      noise.current = noise.current ? noise.current + 0.1 * (now - noise.current) : now
      if (seen.overloaded) overAt.current = Date.now()
      setOver(Date.now() - overAt.current < 2000)
      setHeard((old) => (old?.center_hz === seen.center_hz && old.width_hz === seen.width_hz ? old : { center_hz: seen.center_hz, width_hz: seen.width_hz }))
      requestAnimationFrame(() => draw.current())
    }).then((stop) => (gone ? stop() : (off = stop)))
    backend.scope(name).catch((e) => onProblem(String(e)))
    return () => {
      gone = true
      off?.()
      backend.scope(null).catch(() => {})
    }
  }, [backend, name])
  useEffect(() => {
    const sizes = new ResizeObserver(() => box.current && setWidth(box.current.clientWidth))
    sizes.observe(box.current!)
    return () => sizes.disconnect()
  }, [])

  const view: View = useMemo(() => viewOf(heard ?? { center_hz: null, width_hz: 1 }, spanHz, dialHz), [heard, spanHz, dialHz])
  const known = heard !== null && heard.center_hz !== null
  const marks = known ? marksOf(plan, region, settings.scopeAll ? null : mode, view) : []
  const words = useMemo(() => paletteWords(palette.colors), [palette])
  draw.current = () => {
    const element = canvas.current
    const context = element?.getContext("2d", { alpha: false })
    if (!element || !context) return
    const wide = Math.max(1, width)
    if (element.width !== wide) element.width = wide
    const image = context.createImageData(wide, TRACE + ROWS)
    const pixels = new Uint32Array(image.data.buffer).fill(words[0]!)
    const dark = noise.current - 6
    const part = (level: number) => Math.min(1, Math.max(0, (level - dark) / (2 * SPAN_DB)))
    kept.current.forEach(({ line, levels }, row) => {
      const columns = scopeColumns(levels, line, view, wide)
      for (let x = 0; x < wide; x++) {
        const level = part(columns[x]!)
        pixels[(TRACE + row) * wide + x] = words[Math.round(255 * level)]!
        if (row === 0) for (let y = TRACE - 1; y >= TRACE - 1 - level * (TRACE - 2); y--) pixels[y * wide + x] = words[Math.round(255 * Math.max(0.35, (TRACE - 1 - y) / TRACE))]!
      }
    })
    context.putImageData(image, 0, 0)
  }
  useEffect(() => draw.current(), [view, words, width])

  const x = (hz: number) => (100 * (hz - view.lowHz)) / (view.highHz - view.lowHz)
  const between = ({ lowHz, highHz }: View) => {
    const [from, to] = [Math.max(0, x(lowHz)), Math.min(100, x(highHz))]
    return { left: `${from}%`, width: `max(2px, ${to - from}%)` }
  }
  const hzAt = (e: { clientX: number; currentTarget: Element }) => {
    const { left, width } = e.currentTarget.getBoundingClientRect()
    return view.lowHz + ((e.clientX - left) / width) * (view.highHz - view.lowHz)
  }
  const go = (hz: number) => clickAt(hz, marks, side, settings.centerHz)
  const newest = kept.current[0]
  const levelAt = (hz: number) => (newest ? scopeColumns(newest.levels, newest.line, { lowHz: hz - 1, highHz: hz + 1 }, 1)[0]! : 0)
  return (
    <section aria-label="Scope of the band" className="shrink-0 border-b border-line">
      <div className="flex flex-wrap items-center gap-2 px-2 py-1 text-xs">
        <select aria-label="Stream for the scope" className={FIELD} value={name ?? ""} onFocus={look} onChange={(e) => onSettings({ scopeName: e.target.value || null })}>
          <option value="">Choose a stream…</option>
          {name && !streams.some((s) => s.name === name) && <option value={name}>{name} (not running)</option>}
          {streams.map((s) => <option key={s.name} value={s.name}>{s.name}, {s.from}, {s.rate_hz / 1000} kHz</option>)}
        </select>
        <select aria-label="Width of the scope" className={FIELD} value={spanHz} onChange={(e) => onSettings({ scopeSpanHz: Number(e.target.value) })}>
          {SPANS_HZ.map((hz) => <option key={hz} value={hz}>{hz ? `${hz / 1000} kHz` : "All of it"}</option>)}
        </select>
        <select aria-label="Shade the places of" className={FIELD} value={settings.scopeAll ? "all" : "mode"} onChange={(e) => onSettings({ scopeAll: e.target.value === "all" })}>
          <option value="mode">This mode</option>
          <option value="all">All modes</option>
        </select>
        {over && <span role="status" className="font-bold text-amber">Receiver overloaded</span>}
        <span className="min-w-0 truncate font-mono text-muted">{at !== null && known && hoverText(at, levelAt(at), marks, onTune && go(at).hz)}</span>
        <Button size="sm" variant="ghost" className="ml-auto" onClick={() => onSettings({ scope: false })}>Close</Button>
      </div>
      {(!name || why) && (
        <div role="status" className="px-2 pb-2 text-xs">
          <p>{why ? `No scope: ${why}. It is looked for again.` : "The scope needs the I/Q of a receiver on this computer."}</p>
          {(why || !streams.length) && <p className="text-muted">Start FathomSDR with <span className="font-mono">fathomsdr serve --as &quot;My receiver&quot;</span> and its radio, then choose that name here. The waterfall below works without it.</p>}
        </div>
      )}
      <div className={cn("relative h-4 font-mono text-[11px] text-muted", !heard && "hidden")} aria-hidden>
        {scopeTicks(view, width).map((t) => <span key={t.hz} className="absolute -translate-x-1/2 whitespace-nowrap" style={{ left: `clamp(4ch, ${x(t.hz)}%, calc(100% - 4ch))` }}>{t.text}</span>)}
      </div>
      <div
        ref={box}
        className={cn("relative overflow-hidden", !heard && "h-0", onTune && known ? "cursor-crosshair" : "cursor-default")}
        onPointerMove={(e) => setAt(hzAt(e))} onPointerLeave={() => setAt(null)}
        onClick={(e) => {
          if (!onTune || !known) return
          const to = go(hzAt(e))
          onTune(to.hz, to.rig)
        }}
      >
        <canvas ref={canvas} height={TRACE + ROWS} className="block w-full" style={{ height: TRACE + ROWS }} />
        {known && outside(view).map((part) => <div key={part.lowHz} className="pointer-events-none absolute inset-y-0 bg-black/60" style={between(part)} />)}
        {marks.map((m) => (
          <div key={m.place.id} className="pointer-events-none absolute inset-y-0 overflow-hidden border-l border-foam bg-foam/20" style={between(m)}>
            <span className="bg-black/60 px-0.5 text-[10px] text-white">{m.name}</span>
          </div>
        ))}
        {known && marked && marked.markers.length > 0 && <BandMarkerLayer markers={marked.markers} now={marked.now} top={16} rows={3} at={(hz) => x(hz) / 100} onTune={() => {}} onDouble={marked.onLog} hint={LOG_HINT} />}
        {known && dialHz !== null && dialHz >= view.lowHz && dialHz <= view.highHz && (
          <div className="pointer-events-none absolute inset-y-0 border-x border-amber bg-amber/20" style={between(side ? { lowHz: Math.min(dialHz, dialHz + side * audioHz), highHz: Math.max(dialHz, dialHz + side * audioHz) } : { lowHz: dialHz, highHz: dialHz })} />
        )}
      </div>
    </section>
  )
}
