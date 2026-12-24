import { BUILT_IN_PALETTES, findPalette, paletteWords } from "@fathom/waterfall"
import { useEffect, useRef, useState } from "react"
import { COLUMNS, elapsed, fftSize, kHz, levels, LINES, lineSamples, overloadSamples, passband, runs, segmentAt, ticks, type Info, type Receiver, type View } from "./recording.ts"
import { stationName, type Station } from "./stations.ts"
import type { Workspace } from "./pkg/fathomsdr_web.js"

type Props = {
  workspace: Workspace
  data: Blob
  info: Info
  total: number
  view: View
  centerHz: number
  sample: number
  receivers: Receiver[]
  selected: number | null
  stations: Station[]
  onPick: (offsetHz: number, sample: number) => void
}

/** Time runs down the picture, from the start of the part shown. */
export function Waterfall({ workspace, data, info, total, view, centerHz, sample, receivers, selected, stations, onPick }: Props) {
  const canvas = useRef<HTMLCanvasElement>(null)
  const lines = useRef<(Float32Array | undefined)[]>([])
  const [palette, setPalette] = useState("ocean")
  const [contrast, setContrast] = useState(0)
  const [drawn, setDrawn] = useState(0)
  const [failed, setFailed] = useState("")
  /** Lines in which the receiver was overloaded, and whether every sample was looked at. */
  const [overload, setOverload] = useState<{ lines: boolean[]; all: boolean } | null>(null)

  // Compute lines from coarse to fine, so the whole picture shows early.
  useEffect(() => {
    let stopped = false
    lines.current = Array.from({ length: LINES })
    setDrawn(0)
    setFailed("")
    setOverload(null)
    const size = fftSize(info.rate, view)
    const run = async () => {
      let count = 0
      let shown = performance.now()
      for (const step of [8, 4, 2, 1]) {
        for (let line = 0; line < LINES; line += step) {
          if (lines.current[line]) continue
          const [from, to] = lineSamples(view, line, size, total)
          const bytes = new Uint8Array(await data.slice(from * info.sampleBytes, to * info.sampleBytes).arrayBuffer())
          if (stopped) return
          lines.current[line] = workspace.line(bytes, size, view.low, view.high, COLUMNS)
          count += 1
          if (performance.now() - shown > 50) {
            setDrawn(count)
            await new Promise(done => setTimeout(done))
            if (stopped) return
            shown = performance.now()
          }
        }
      }
      setDrawn(count)
      // It does not depend on the frequencies shown, but the picture comes first.
      const over: boolean[] = []
      let whole = true
      for (let line = 0; line < LINES; line += 1) {
        const [from, to, all] = overloadSamples(view, line, total)
        const bytes = new Uint8Array(await data.slice(from * info.sampleBytes, to * info.sampleBytes).arrayBuffer())
        if (stopped) return
        over.push(workspace.clipped(bytes) > 0)
        whole &&= all
        if (performance.now() - shown > 50) {
          await new Promise(done => setTimeout(done))
          if (stopped) return
          shown = performance.now()
        }
      }
      setOverload({ lines: over, all: whole })
    }
    run().catch((e: unknown) => { if (!stopped) setFailed(`The file could not be read: ${e instanceof Error ? e.message : String(e)}`) })
    return () => { stopped = true }
  }, [workspace, data, info, total, view.low, view.high, view.from, view.to])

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
      last = lines.current[y] ?? last
      if (!last) continue
      for (let x = 0; x < COLUMNS; x += 1) {
        const t = ((last[x] ?? -200) - low) / Math.max(1, top - low)
        pixels[y * COLUMNS + x] = words[Math.round(Math.min(1, Math.max(0, t)) * 255)]!
      }
    }
    context.putImageData(image, 0, 0)
  }, [drawn, palette, contrast])

  const x = (offset: number) => ((offset - view.low) / (view.high - view.low)) * 100
  const overloaded = overload ? runs(overload.lines) : []
  const y = (at: number) => ((at - view.from) / (view.to - view.from)) * 100
  return (
    <section aria-label="Waterfall" className="flex min-w-0 flex-col gap-1">
      <div className="flex flex-wrap items-center gap-4 text-sm">
        <label className="flex items-center gap-2">Colours
          <select className="h-8 rounded-md border border-line bg-abyss px-2" value={palette} onChange={e => setPalette(e.target.value)}>
            {BUILT_IN_PALETTES.map(p => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
        </label>
        <label className="flex items-center gap-2">Brightness
          <input type="range" min={-30} max={50} value={contrast} onChange={e => setContrast(e.target.valueAsNumber)} />
        </label>
        <span className="text-muted">{failed || (drawn < LINES ? `Drawing, ${Math.round((drawn / LINES) * 100)}%` : `${elapsed(view.from, info.rate)} to ${elapsed(view.to, info.rate)}`)}</span>
        {overload && (overloaded.length > 0
          ? <span className="text-amber">Overloaded in {(() => { const part = (100 * overload.lines.filter(Boolean).length) / LINES; return part < 1 ? "less than 1" : Math.round(part) })()}% of this part, marked at the left. Less gain would help{overload.all ? "" : ". Only a part of the samples was looked at"}</span>
          : !overload.all && <span className="text-muted">No overload in the samples looked at, which are not all</span>)}
      </div>
      <div className="relative h-5 overflow-hidden text-xs text-muted" aria-hidden>
        {ticks(centerHz + view.low, centerHz + view.high).map(f => (
          <span key={f} className="absolute -translate-x-1/2 font-mono" style={{ left: `${x(f - centerHz)}%` }}>{kHz(f)}</span>
        ))}
      </div>
      <div className="relative">
        <canvas ref={canvas} width={COLUMNS} height={LINES} role="img" className="block h-[56vh] w-full cursor-crosshair rounded-md bg-black"
          aria-label={`Waterfall from ${kHz(centerHz + view.low)} to ${kHz(centerHz + view.high)} kHz. Set receivers in the list to tune by keyboard.`}
          onClick={e => {
            const box = e.currentTarget.getBoundingClientRect()
            onPick(view.low + ((e.clientX - box.left) / box.width) * (view.high - view.low), view.from + ((e.clientY - box.top) / box.height) * (view.to - view.from))
          }} />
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
          {info.segments.filter(s => s.start > view.from && s.start < view.to).map(s => (
            <path key={s.start} d={`M0 ${y(s.start)}H100`} stroke="white" strokeDasharray="4 4" vectorEffect="non-scaling-stroke" />
          ))}
          {overloaded.map(([from, after]) => (
            <rect key={from} y={(100 * from) / LINES} width={0.8} height={Math.max(0.4, (100 * (after - from)) / LINES)} fill="#ff3b30" />
          ))}
          {sample >= view.from && sample <= view.to && <path d={`M0 ${y(sample)}H100`} stroke="white" strokeWidth={2} vectorEffect="non-scaling-stroke" />}
        </svg>
        {stations.map(s => ({ ...s, left: x(s.hz - centerHz) })).filter(s => s.left > 0 && s.left < 100).map(s => {
          const tuned = receivers.some(r => r.dialHz === s.hz)
          return (
            <span key={s.hz} className={`pointer-events-none absolute top-0 -translate-x-1/2 border-l px-1 text-xs whitespace-nowrap ${tuned ? "border-white bg-white text-black" : "border-white bg-black/70 text-white"}`} style={{ left: `${s.left}%` }}>
              {stationName(s.hz)}
            </span>
          )
        })}
        {info.segments.filter(s => s.start > view.from && s.start < view.to).map(s => (
          <span key={s.start} className="pointer-events-none absolute left-1 bg-black/70 px-1 text-xs text-white" style={{ top: `${y(s.start)}%` }}>
            {segmentAt(info, s.start).centerHz === null ? "New capture" : `Retuned to ${kHz(s.centerHz!)} kHz`}{s.lost ? ", samples missing before it" : ""}
          </span>
        ))}
      </div>
    </section>
  )
}
