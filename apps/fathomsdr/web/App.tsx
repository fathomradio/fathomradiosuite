import { Button } from "@fathom/ui"
import { useEffect, useMemo, useRef, useState } from "react"
import exampleMeta from "../examples/scan-net.sigmf-meta?raw"
import exampleData from "../examples/scan-net.sigmf-data?url"
import { Workspace } from "./pkg/fathomsdr_web.js"
import { Player, type Heard } from "./player.ts"
import { elapsed, kHz, MODES, pairFiles, parseKHz, segmentAt, timePage, utcAt, zoomed, type Info, type Mode, type Receiver, type View } from "./recording.ts"
import { Waterfall } from "./Waterfall.tsx"

const FIELD = "h-8 rounded-md border border-line bg-abyss px-2 text-sm"
const MAX_RECEIVERS = 8

type Open = { name: string; data: Blob; workspace: Workspace; info: Info; total: number }

function load(name: string, meta: string, data: Blob): Open {
  const workspace = new Workspace(meta)
  const info = JSON.parse(workspace.info()) as Info
  const total = Math.floor(data.size / info.sampleBytes)
  if (total === 0) throw Error(`${name} has no samples.`)
  if (info.segments.every(s => s.centerHz === null)) throw Error(`${name} does not say what frequency it was recorded on.`)
  return { name, data, workspace, info, total }
}
const text = (e: unknown) => (e instanceof Error ? e.message : String(e))

export function App() {
  const [open, setOpen] = useState<Open | null>(null)
  const [message, setMessage] = useState("")
  const choose = async (files: File[]) => {
    const pair = pairFiles(files)
    if ("error" in pair) return setMessage(pair.error)
    try {
      setOpen(load(pair.meta.name.replace(/\.sigmf-meta$/, ""), await pair.meta.text(), pair.data))
      setMessage("")
    } catch (e) { setMessage(text(e)) }
  }
  const example = async () => {
    try {
      setOpen(load("Example: a made-up carrier on 7106 kHz", exampleMeta, await (await fetch(exampleData)).blob()))
      setMessage("")
    } catch (e) { setMessage(text(e)) }
  }
  return (
    <div className="flex min-h-dvh flex-col">
      <header className="flex flex-wrap items-center gap-4 border-b border-line bg-panel px-4 py-2">
        <h1 className="text-base font-semibold">FathomSDR</h1>
        <label className="flex items-center gap-2 text-sm">
          Open a recording (both SigMF files)
          <input type="file" multiple accept=".sigmf-meta,.sigmf-data" className="max-w-56"
            onChange={e => { const files = [...(e.target.files ?? [])]; e.target.value = ""; if (files.length > 0) void choose(files) }} />
        </label>
      </header>
      {message && <p role="alert" className="px-4 py-2">{message}</p>}
      {open ? <Recording key={open.name + open.total} open={open} /> : (
        <main className="flex max-w-xl flex-col gap-3 p-6">
          <h2 className="text-lg font-semibold">Look at and listen to an I/Q recording</h2>
          <p>Choose a recording's .sigmf-meta and .sigmf-data files together. They are read on this device and sent nowhere. FathomSDR only receives.</p>
          <div><Button variant="outline" onClick={() => void example()}>Show an example</Button></div>
        </main>
      )}
    </div>
  )
}

function Recording({ open }: { open: Open }) {
  const { workspace, data, info, total } = open
  const first = info.segments.find(s => s.centerHz !== null)!.centerHz!
  const [receivers, setReceivers] = useState<Receiver[]>([])
  const [selected, setSelected] = useState<number | null>(null)
  const [heard, setHeard] = useState<Record<number, Heard>>({})
  const [problem, setProblem] = useState("")
  const [sample, setSample] = useState(0)
  const [playing, setPlaying] = useState(false)
  const [pageS, setPageS] = useState(0)
  const [span, setSpan] = useState<View>({ low: -info.rate / 2, high: info.rate / 2, from: 0, to: total })
  const ids = useRef(1)
  const player = useRef<Player | null>(null)
  const view = timePage(span, info.rate, total, sample, pageS)
  const center = segmentAt(info, sample).centerHz ?? first

  useEffect(() => {
    const p = new Player(workspace, data, info.rate, info.sampleBytes, total, why => {
      setPlaying(false)
      setSample(p.position())
      setProblem(why)
    })
    player.current = p
    return () => { p.close(); player.current = null }
  }, [workspace, data, info, total])

  useEffect(() => {
    if (!playing) return
    const timer = setInterval(() => {
      const p = player.current
      if (!p?.playing) return
      setSample(p.position())
      const events = p.due()
      if (events.length > 0) setHeard(old => ({ ...old, ...Object.fromEntries(events.map(e => [e.id, e])) }))
    }, 100)
    return () => clearInterval(timer)
  }, [playing])

  const start = (at: number, list = receivers) => {
    setHeard({})
    setProblem("")
    setPlaying(true)
    void player.current?.play(at >= total ? 0 : at, list)
  }
  const stop = () => {
    player.current?.stop()
    setPlaying(false)
    setSample(player.current?.position() ?? 0)
  }
  const seek = (to: number) => {
    const at = Math.min(total, Math.max(0, Math.round(to)))
    setSample(at)
    if (playing) start(at)
    else player.current?.seek(at)
  }

  /** Give the receivers to the engine. Nothing changes if one is refused. */
  const apply = (r: Receiver, list: Receiver[]) => {
    try {
      workspace.set_receiver(r.id, r.dialHz, r.widthHz, r.mode, r.squelch, r.blanker, r.reduceDb, center)
    } catch (e) {
      setProblem(`${kHz(r.dialHz)} kHz ${MODES[r.mode].name}: ${text(e)}.`)
      return false
    }
    setProblem("")
    setReceivers(list)
    if (playing) start(player.current?.position() ?? sample, list)
    return true
  }
  const add = (dialHz: number) => {
    const r: Receiver = { id: ids.current, dialHz, widthHz: MODES.am.widthHz, mode: "am", squelch: false, blanker: false, reduceDb: 0, volume: 0.5, muted: false }
    // Near an edge or in a narrow capture, start with what fits.
    const room = 2 * (info.rate / 2 - Math.abs(dialHz - center))
    r.widthHz = Math.max(100, Math.min(r.widthHz, Math.floor(room / 100) * 100))
    if (!apply(r, [...receivers, r])) return
    ids.current += 1
    setSelected(r.id)
  }
  const change = (id: number, part: Partial<Receiver>) => {
    const old = receivers.find(r => r.id === id)
    if (!old) return
    const next = { ...old, ...part }
    const list = receivers.map(r => (r.id === id ? next : r))
    if ("volume" in part || "muted" in part) {
      setReceivers(list)
      player.current?.setVolumes(list)
    } else apply(next, list)
  }
  const remove = (id: number) => {
    const list = receivers.filter(r => r.id !== id)
    workspace.remove_receiver(id)
    setReceivers(list)
    if (selected === id) setSelected(null)
    if (playing) start(player.current?.position() ?? sample, list)
  }
  const pick = (offset: number, at: number) => {
    const pickedCenter = segmentAt(info, at).centerHz ?? first
    if (pickedCenter !== center) {
      seek(at)
      setProblem(`The recording is on ${kHz(pickedCenter)} kHz there, so playback moved to it. Click again to tune.`)
      return
    }
    const hz = Math.round((center + offset) / 10) * 10
    if (selected === null) add(hz)
    else change(selected, { dialHz: hz })
  }
  const chosen = receivers.find(r => r.id === selected)
  const zoom = (factor: number) => setSpan(zoomed(span, info.rate, factor, chosen ? chosen.dialHz - center : (span.low + span.high) / 2))
  const utc = utcAt(info, sample)
  const summary = useMemo(() => `${kHz(info.rate)} kS/s, ${info.format}, ${elapsed(total, info.rate)} long, ${info.segments.length} ${info.segments.length === 1 ? "capture" : "captures"}`, [info, total])

  return (
    <main className="grid flex-1 gap-4 p-4 lg:grid-cols-[minmax(0,1fr)_22rem]">
      <div className="flex min-w-0 flex-col gap-3">
        <div className="flex flex-wrap items-baseline gap-x-3">
          <h2 className="font-medium">{open.name}</h2>
          <span className="text-sm text-muted">{summary}</span>
        </div>
        <Waterfall workspace={workspace} data={data} info={info} total={total} view={view} centerHz={center} sample={sample}
          receivers={receivers} selected={selected} onPick={pick} />
        <div className="flex flex-wrap items-center gap-3 text-sm">
          <Button size="sm" onClick={() => (playing ? stop() : start(sample))} disabled={!playing && receivers.length === 0}>{playing ? "Stop" : "Play"}</Button>
          <Button size="sm" variant="outline" onClick={() => seek((player.current?.position() ?? sample) - 5 * info.rate)}>Back 5 s</Button>
          <input type="range" aria-label="Place in the recording" className="min-w-40 flex-1" min={0} max={total} step={Math.max(1, Math.round(info.rate / 10))} value={sample}
            aria-valuetext={`${elapsed(sample, info.rate)} of ${elapsed(total, info.rate)}`} onChange={e => seek(e.target.valueAsNumber)} />
          <span className="font-mono">{elapsed(sample, info.rate)}{utc && ` | ${utc}`}</span>
        </div>
        <div className="flex flex-wrap items-center gap-3 text-sm">
          <span>Frequency</span>
          <Button size="sm" variant="outline" onClick={() => zoom(2)}>Zoom in</Button>
          <Button size="sm" variant="outline" onClick={() => zoom(0.5)}>Zoom out</Button>
          <label className="flex items-center gap-2">Time shown
            <select className={FIELD} value={pageS} onChange={e => setPageS(Number(e.target.value))}>
              <option value={0}>All</option>
              {[600, 60, 10].filter(s => s * info.rate < total).map(s => <option key={s} value={s}>{s >= 60 ? `${s / 60} min` : `${s} s`}</option>)}
            </select>
          </label>
        </div>
      </div>
      <section aria-label="Receivers" className="flex min-w-0 flex-col gap-3">
        <div className="flex items-center justify-between">
          <h2 className="font-medium">Receivers</h2>
          <Button size="sm" variant="outline" disabled={receivers.length >= MAX_RECEIVERS} onClick={() => add(Math.round(center + (span.low + span.high) / 2))}>Add receiver</Button>
        </div>
        {problem && <p role="alert" className="text-sm text-amber">{problem}</p>}
        {receivers.length === 0 && <p className="text-sm text-muted">Click a signal in the waterfall, or add a receiver and type its frequency.</p>}
        {receivers.map(r => (
          <ReceiverCard key={r.id} receiver={r} selected={r.id === selected} heard={playing ? heard[r.id] : undefined}
            onSelect={() => setSelected(r.id === selected ? null : r.id)} onChange={part => change(r.id, part)} onRemove={() => remove(r.id)} />
        ))}
        <p className="text-xs text-muted">Leave noise reduction off for signals you will decode.</p>
      </section>
    </main>
  )
}

function ReceiverCard({ receiver: r, selected, heard, onSelect, onChange, onRemove }: {
  receiver: Receiver; selected: boolean; heard: Heard | undefined
  onSelect: () => void; onChange: (part: Partial<Receiver>) => void; onRemove: () => void
}) {
  const [freq, setFreq] = useState(kHz(r.dialHz))
  const [width, setWidth] = useState(String(r.widthHz))
  useEffect(() => setFreq(kHz(r.dialHz)), [r.dialHz])
  useEffect(() => setWidth(String(r.widthHz)), [r.widthHz])
  const name = `Receiver ${r.id}`
  const state = heard?.state === "outside" ? "Outside this part of the recording"
    : !r.squelch ? "" : heard?.state === "open" ? `Signal, ${Math.round(heard.snrDb ?? 0)} dB over the noise` : "Waiting for a signal"
  const tune = () => {
    const hz = parseKHz(freq)
    if (hz === null) setFreq(kHz(r.dialHz))
    else if (hz !== r.dialHz) onChange({ dialHz: hz })
  }
  const widen = () => {
    const hz = Number(width)
    if (hz >= 50 && hz !== r.widthHz) onChange({ widthHz: hz })
    else setWidth(String(r.widthHz))
  }
  return (
    <fieldset className={`flex flex-col gap-2 rounded-md border p-3 text-sm ${selected ? "border-amber" : "border-line"}`}>
      <legend className="px-1">{name}</legend>
      <div className="flex flex-wrap items-center gap-2">
        <input className={`${FIELD} w-24 font-mono`} aria-label={`${name} frequency in kHz`} value={freq} onChange={e => setFreq(e.target.value)}
          onBlur={tune} onKeyDown={e => e.key === "Enter" && tune()} />
        <span>kHz</span>
        <select className={FIELD} aria-label={`${name} mode`} value={r.mode} onChange={e => { const mode = e.target.value as Mode; onChange({ mode, widthHz: MODES[mode].widthHz }) }}>
          {Object.entries(MODES).map(([id, m]) => <option key={id} value={id}>{m.name}</option>)}
        </select>
        <input className={`${FIELD} w-16 font-mono`} aria-label={`${name} width in hertz`} value={width} inputMode="numeric" onChange={e => setWidth(e.target.value)}
          onBlur={widen} onKeyDown={e => e.key === "Enter" && widen()} />
        <span>Hz</span>
      </div>
      <div className="flex flex-wrap items-center gap-3">
        <label className="flex items-center gap-1"><input type="checkbox" checked={r.squelch} onChange={e => onChange({ squelch: e.target.checked })} /> Squelch</label>
        <label className="flex items-center gap-1"><input type="checkbox" checked={r.blanker} onChange={e => onChange({ blanker: e.target.checked })} /> Noise blanker</label>
        <label className="flex items-center gap-1"><input type="checkbox" checked={r.reduceDb > 0} onChange={e => onChange({ reduceDb: e.target.checked ? 12 : 0 })} /> Noise reduction</label>
      </div>
      <div className="flex flex-wrap items-center gap-3">
        <label className="flex items-center gap-2">Volume <input type="range" className="w-28" min={0} max={1} step={0.05} value={r.volume} onChange={e => onChange({ volume: e.target.valueAsNumber })} /></label>
        <label className="flex items-center gap-1"><input type="checkbox" checked={r.muted} onChange={e => onChange({ muted: e.target.checked })} /> Mute</label>
      </div>
      <div className="flex items-center gap-2">
        <Button size="sm" variant="outline" aria-pressed={selected} onClick={onSelect}>{selected ? "Tuning by click" : "Tune by click"}</Button>
        <Button size="sm" variant="ghost" onClick={onRemove}>Remove</Button>
      </div>
      {state && <p className="text-muted">{state}</p>}
    </fieldset>
  )
}
