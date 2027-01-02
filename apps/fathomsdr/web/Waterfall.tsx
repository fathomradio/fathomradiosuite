import { BUILT_IN_PALETTES, findPalette, paletteWords } from "@fathom/waterfall"
import { useEffect, useRef, useState } from "react"
import { liveLineSamples } from "./live.ts"
import { COLUMNS, elapsed, fftSize, kHz, levels, LINES, lineOrder, lineSamples, overloadSamples, passband, runs, segmentAt, ticks, type Info, type Receiver, type View } from "./recording.ts"
import { named, stationName, type Station } from "./stations.ts"
import { Tuner } from "./Tuner.tsx"
import type { Engine } from "./engine.ts"

type Props = {
  engine: Engine
  info: Info
  total: number
  /** The first sample a live receiver still has. Null for a recording. */
  liveFrom: number | null
  view: View
  centerHz: number
  sample: number
  receivers: Receiver[]
  selected: number | null
  stations: Station[]
  onPick: (offsetHz: number, sample: number) => void
  /** The selected receiver was dragged or tuned by key. */
  onTune: (to: Pick<Receiver, "dialHz" | "widthHz">) => void
}

/** The lines of a live receiver, by where they start. They are kept while the picture moves. */
interface Kept { key: string; lines: Map<number, Float32Array>; clipped: Map<number, number>; asked: Set<number>; all: boolean }

/** Room for the name of a station. */
const LABEL_PX = 76

/** Time runs down the picture, from the start of the part shown. */
export function Waterfall({ engine, info, total, liveFrom, view, centerHz, sample, receivers, selected, stations, onPick, onTune }: Props) {
  const canvas = useRef<HTMLCanvasElement>(null)
  const lines = useRef<(Float32Array | undefined)[]>([])
  const kept = useRef<Kept | null>(null)
  const live = liveFrom !== null
  const [palette, setPalette] = useState("ocean")
  const [contrast, setContrast] = useState(0)
  const [drawn, setDrawn] = useState(0)
  const [failed, setFailed] = useState("")
  /** Lines in which the receiver was overloaded, and whether every sample was looked at. */
  const [overload, setOverload] = useState<{ lines: boolean[]; all: boolean } | null>(null)

  // Compute lines from coarse to fine, so the whole picture shows early.
  useEffect(() => {
    if (live) return
    let stopped = false
    lines.current = Array.from({ length: LINES })
    setDrawn(0)
    setFailed("")
    setOverload(null)
    const size = fftSize(info.rate, view)
    const run = async () => {
      const on = () => !stopped
      const picture = lines.current
      let count = 0
      let shown = performance.now()
      const jobs = lineOrder(LINES).map(line => {
        const [from, to] = lineSamples(view, line, size, total)
        return { line, from, to }
      })
      await engine.lines(jobs, size, view.low, view.high, COLUMNS, on, (line, got) => {
        picture[line] = got
        count += 1
        if (performance.now() - shown > 50) {
          setDrawn(count)
          shown = performance.now()
        }
      })
      if (stopped) return
      setDrawn(count)
      // It does not depend on the frequencies shown, but the picture comes first.
      const parts = Array.from({ length: LINES }, (_, line) => overloadSamples(view, line, total))
      const counts = await engine.clipped(parts.map(([from, to]) => [from, to] as const), on)
      if (stopped) return
      setOverload({ lines: counts.map(n => n > 0), all: parts.every(([, , all]) => all) })
    }
    run().catch((e: unknown) => { if (!stopped) setFailed(`Cannot read the file: ${e instanceof Error ? e.message : String(e)}`) })
    return () => { stopped = true }
  }, [engine, info, total, live, view.low, view.high, view.from, view.to])

  // A live picture only works out the lines that are new, the newest first.
  useEffect(() => {
    if (liveFrom === null) return
    const step = (view.to - view.from) / LINES
    const size = fftSize(info.rate, view)
    const key = [view.low, view.high, step].join(" ")
    if (kept.current?.key !== key) kept.current = { key, lines: new Map(), clipped: new Map(), asked: new Set(), all: true }
    const store = kept.current
    for (const at of store.asked) if (at < view.from) { store.asked.delete(at); store.lines.delete(at); store.clipped.delete(at) }
    const jobs: { line: number; from: number; to: number }[] = []
    for (let at = view.to - step; at >= view.from; at -= step) {
      const [from, to] = liveLineSamples(at, step, size)
      if (from < liveFrom || store.asked.has(at)) continue
      store.asked.add(at)
      jobs.push({ line: at, from, to })
    }
    const on = () => kept.current === store
    const show = () => {
      // The view may have moved on since. What came late shows in the next picture.
      lines.current = Array.from({ length: LINES }, (_, n) => store.lines.get(view.from + n * step))
      const clipped = Array.from({ length: LINES }, (_, n) => (store.clipped.get(view.from + n * step) ?? 0) > 0)
      setOverload({ lines: clipped, all: store.all })
      setDrawn(view.to)
    }
    show()
    if (jobs.length === 0) return
    const parts = jobs.map(job => overloadSamples({ ...view, from: job.line, to: job.line + LINES * step }, 0, job.line + step))
    store.all &&= parts.every(([, , all]) => all)
    engine.lines(jobs, size, view.low, view.high, COLUMNS, on, (at, got) => store.lines.set(at, got))
      .then(() => engine.clipped(parts.map(([from, to]) => [from, to] as const), on))
      .then(counts => { if (on()) counts.forEach((n, k) => store.clipped.set(jobs[k]!.line, n)) })
      // Samples that went before they were looked at leave an empty line.
      .catch(() => {})
  }, [engine, info.rate, live, view.low, view.high, view.from, view.to])

  useEffect(() => {
    const context = canvas.current?.getContext("2d")
    if (!context || drawn === 0) return
    const [low, high] = levels(lines.current.filter(l => l !== undefined))
    const top = high - contrast
    const words = paletteWords(findPalette(palette, []).colors)
    const image = context.createImageData(COLUMNS, LINES)
    const pixels = new Uint32Array(image.data.buffer)
    let last: Float32Array | undefined
    for (let y = 0; y < LINES; y += 1) {
      last = lines.current[y] ?? (live ? undefined : last)
      if (!last) continue
      for (let x = 0; x < COLUMNS; x += 1) {
        const t = ((last[x] ?? -200) - low) / Math.max(1, top - low)
        pixels[y * COLUMNS + x] = words[Math.round(Math.min(1, Math.max(0, t)) * 255)]!
      }
    }
    context.putImageData(image, 0, 0)
  }, [drawn, live, palette, contrast])

  const x = (offset: number) => ((offset - view.low) / (view.high - view.low)) * 100
  const overloaded = overload ? runs(overload.lines) : []
  const y = (at: number) => ((at - view.from) / (view.to - view.from)) * 100
  const tuned = new Set(receivers.map(r => r.dialHz))
  const shown = named(stations.map(s => ({ ...s, at: x(s.hz - centerHz) })).filter(s => s.at > 0 && s.at < 100), tuned, (100 * LABEL_PX) / (canvas.current?.clientWidth || 900))
  return (
    <section aria-label="Waterfall" className="flex min-w-0 flex-col gap-1">
      <div className="flex flex-wrap items-center gap-4 text-sm">
        <label className="flex items-center gap-2">Palette
          <select className="h-8 rounded-md border border-line bg-abyss px-2" value={palette} onChange={e => setPalette(e.target.value)}>
            {BUILT_IN_PALETTES.map(p => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
        </label>
        <label className="flex items-center gap-2">Brightness
          <input type="range" min={-30} max={50} value={contrast} onChange={e => setContrast(e.target.valueAsNumber)} />
        </label>
        <span className="text-muted">{failed || (live ? `The last ${elapsed(view.to - view.from, info.rate)}` : drawn < LINES ? `Drawing, ${Math.round((drawn / LINES) * 100)}%` : `${elapsed(view.from, info.rate)} to ${elapsed(view.to, info.rate)}`)}</span>
        {overload && (overloaded.length > 0
          ? <span className="text-amber">Overloaded in {(() => { const part = (100 * overload.lines.filter(Boolean).length) / LINES; return part < 1 ? "less than 1" : Math.round(part) })()}% of this view, marked in red at the left. Use less gain{live ? "" : " when you record"}{overload.all ? "" : ". Checked in part"}</span>
          : !overload.all && <span className="text-muted">No overload found. Checked in part</span>)}
      </div>
      <div className="relative h-5 overflow-hidden text-xs text-muted" aria-hidden>
        {ticks(centerHz + view.low, centerHz + view.high).map(f => (
          <span key={f} className="absolute -translate-x-1/2 font-mono" style={{ left: `${x(f - centerHz)}%` }}>{kHz(f)}</span>
        ))}
      </div>
      <div className="relative">
        <canvas ref={canvas} width={COLUMNS} height={LINES} role="img" className="block h-[56vh] w-full rounded-md bg-black"
          aria-label={`Waterfall from ${kHz(centerHz + view.low)} to ${kHz(centerHz + view.high)} kHz`} />
        <svg className="pointer-events-none absolute inset-0 h-full w-full" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden>
          {receivers.map(r => {
            const [low, high] = passband(r)
            const left = Math.max(0, x(low - centerHz)), right = Math.min(100, x(high - centerHz))
            return right > 0 && left < 100 && (
              <g key={r.id} opacity={r.id === selected ? 1 : 0.6}>
                <rect x={left} width={Math.max(0.15, right - left)} height={100} fill="white" fillOpacity={0.18} />
                <path d={`M${x(r.dialHz - centerHz)} 0V100`} stroke="white" strokeWidth={r.id === selected ? 2 : 1} vectorEffect="non-scaling-stroke" />
              </g>
            )
          })}
          {info.segments.filter(s => s.start > Math.max(0, view.from) && s.start < view.to).map(s => (
            <path key={s.start} d={`M0 ${y(s.start)}H100`} stroke="white" strokeDasharray="4 4" vectorEffect="non-scaling-stroke" />
          ))}
          {overloaded.map(([from, after]) => (
            <rect key={from} y={(100 * from) / LINES} width={0.8} height={Math.max(0.4, (100 * (after - from)) / LINES)} fill="#ff3b30" />
          ))}
          {sample >= view.from && sample <= view.to && <path d={`M0 ${y(sample)}H100`} stroke="white" strokeWidth={2} vectorEffect="non-scaling-stroke" />}
        </svg>
        {shown.map(s => (
          <span key={s.hz} className={`pointer-events-none absolute top-0 h-2 border-l border-white ${s.named ? "z-10" : ""}`} style={{ left: `${s.at}%` }}>
            {s.named && <span className={`absolute top-0 left-0 -translate-x-1/2 px-1 text-xs whitespace-nowrap ${tuned.has(s.hz) ? "bg-white text-black" : "bg-black/70 text-white"}`}>{stationName(s.hz)}</span>}
          </span>
        ))}
        {info.segments.filter(s => s.start > Math.max(0, view.from) && s.start < view.to).map(s => (
          <span key={s.start} className="pointer-events-none absolute left-1 bg-black/70 px-1 text-xs text-white" style={{ top: `${y(s.start)}%` }}>
            {segmentAt(info, s.start).centerHz === null ? "New capture" : `Retuned to ${kHz(s.centerHz!)} kHz`}{s.lost ? ", with samples missing before it" : ""}
          </span>
        ))}
        <Tuner view={view} centerHz={centerHz} chosen={receivers.find(r => r.id === selected)} onPick={onPick} onTune={onTune} />
      </div>
    </section>
  )
}
