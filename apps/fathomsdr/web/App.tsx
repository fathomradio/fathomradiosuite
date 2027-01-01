import { AppBar, Button, Clock, isTyping, useAppKeys } from "@fathom/ui"
import { useEffect, useMemo, useRef, useState, type RefObject } from "react"
import { Engine, threads } from "./engine.ts"
import EngineWorker from "./engine.worker.ts?worker&inline"
import { Player } from "./player.ts"
import { elapsed, isStereo, kHz, MODES, pairFiles, parseKHz, segmentAt, timePage, utcAt, zoomed, type Heard, type Info, type Mode, type Receiver, type View } from "./recording.ts"
import { BANDS, isFm, merge, readStations, saveStations, stationName, type Band, type Station } from "./stations.ts"
import { adif, canLog, whyNot } from "./draft.ts"
import { readAbout, title, type About } from "./about.ts"
import { Help, SettingsPanel } from "./Help.tsx"
import { sdrReport } from "./report.ts"
import { Waterfall } from "./Waterfall.tsx"

const FIELD = "h-8 rounded-md border border-line bg-abyss px-2 text-sm"
const MAX_RECEIVERS = 8

/** A signal in a made-up recording. */
type Signal = { hz: number; widthHz: number; mode: Mode; about: string }
type Open = { id: number; signals: Signal[]; name: string; engine: Engine; info: Info; total: number }

let opened = 0
async function load(engine: Engine, name: string, meta: string, data: Blob, signals: Signal[] = []): Promise<Open> {
  const info = await engine.open(meta, data)
  const total = Math.floor(data.size / info.sampleBytes)
  if (total === 0) throw Error(`${name} has no samples.`)
  if (info.segments.every(s => s.centerHz === null)) throw Error(`${name} does not give the frequency it was recorded on.`)
  return { id: (opened += 1), signals, name, engine, info, total }
}
/** Recordings the page can make itself. */
const MADE = {
  modes: { button: "All modes", name: "Simulated signals in all modes", seconds: 20 },
  fm: { button: "FM broadcast", name: "Simulated FM stations", seconds: 10 },
}
const text = (e: unknown) => (e instanceof Error ? e.message : String(e))

export function App({ module }: { module: WebAssembly.Module }) {
  const [open, setOpen] = useState<Open | null>(null)
  const [message, setMessage] = useState("")
  /** What the open recording is doing, for a report. */
  const doing = useRef<{ receivers: Receiver[]; problem: string }>({ receivers: [], problem: "" })
  const [busy, setBusy] = useState(false)
  const [help, setHelp] = useState<"last" | "keys" | null>(null)
  const [settings, setSettings] = useState(false)
  const files = useRef<HTMLInputElement>(null)
  useAppKeys({ help: () => setHelp("keys"), settings: () => setSettings(true) })
  /** Open what `get` gives. The recording that was open stays until then. */
  const show = async (get: (engine: Engine) => Promise<Open>) => {
    setBusy(true)
    const engine = new Engine(module, threads(navigator.hardwareConcurrency || 2, MAX_RECEIVERS), () => new EngineWorker())
    try {
      const next = await get(engine)
      open?.engine.close()
      setOpen(next)
      setMessage("")
    } catch (e) {
      engine.close()
      setMessage(text(e))
    } finally { setBusy(false) }
  }
  const choose = async (files: File[]) => {
    const pair = pairFiles(files)
    if ("error" in pair) return setMessage(pair.error)
    await show(async engine => load(engine, pair.meta.name.replace(/\.sigmf-meta$/, ""), await pair.meta.text(), pair.data))
  }
  const example = (kind: keyof typeof MADE) => show(async engine => {
    const { name, seconds } = MADE[kind]
    const made = await engine.make(kind, seconds, percent => setMessage(`Creating the sample… ${percent}%`))
    return load(engine, name, made.meta, made.file, JSON.parse(made.signals) as Signal[])
  })
  return (
    <div className="flex min-h-dvh flex-col">
      <AppBar app="FathomSDR" clock={<Clock />} helpOpen={help !== null} onHelp={() => setHelp("last")} settingsOpen={settings} onSettings={() => setSettings(true)}>
        <Button size="sm" disabled={busy} onClick={() => files.current?.click()}>Open recording…</Button>
        <input ref={files} type="file" multiple hidden accept=".sigmf-meta,.sigmf-data"
          onChange={e => { const picked = [...(e.target.files ?? [])]; e.target.value = ""; if (picked.length > 0) void choose(picked) }} />
        <span role="group" aria-label="Sample recordings" className="flex flex-wrap items-center gap-2 text-sm">
          <span className="text-muted">Samples</span>
          {Object.entries(MADE).map(([kind, m]) => <Button key={kind} size="sm" variant="outline" disabled={busy} title={m.name} onClick={() => void example(kind as keyof typeof MADE)}>{m.button}</Button>)}
        </span>
      </AppBar>
      {help && <Help open={help === "keys" ? "keys" : null} onClose={() => setHelp(null)} report={version => sdrReport({
        version, open: open && { info: open.info, total: open.total, made: open.signals.length > 0 }, receivers: open ? doing.current.receivers : [], problem: message || (open ? doing.current.problem : ""),
      }, Date.now(), navigator.userAgent)} />}
      {settings && <SettingsPanel onClose={() => setSettings(false)} />}
      {message && <p role={busy ? "status" : "alert"} className="px-4 py-2">{message}</p>}
      {open ? <Recording key={open.id} open={open} doing={doing} /> : (
        <main className="mx-auto my-8 flex w-[calc(100%-2rem)] max-w-xl flex-col gap-3 rounded-xl border border-line bg-panel p-6 shadow-sm">
          <h2 className="text-lg font-semibold">Listen to an I/Q recording</h2>
          <p>An I/Q recording holds a whole piece of the spectrum. You can tune any signal in it, as often as you like.</p>
          <p>Press <strong className="font-medium">Open recording…</strong> and select the two files of a SigMF recording together: <code className="font-mono text-sm">.sigmf-meta</code> and <code className="font-mono text-sm">.sigmf-data</code>. They stay on this device.</p>
          <p className="text-sm text-muted">No recording yet? Open one of the samples, then click a signal in the waterfall to hear it.</p>
          <p className="border-t border-line pt-3 text-xs font-medium text-muted">Receive only. No radio needed.</p>
        </main>
      )}
    </div>
  )
}

function Recording({ open, doing }: { open: Open; doing: RefObject<{ receivers: Receiver[]; problem: string }> }) {
  const { engine, info, total } = open
  const first = info.segments.find(s => s.centerHz !== null)!.centerHz!
  const [receivers, setReceivers] = useState<Receiver[]>([])
  const [selected, setSelected] = useState<number | null>(null)
  const [heard, setHeard] = useState<Record<number, Heard>>({})
  const [problem, setProblem] = useState("")
  const [sample, setSample] = useState(0)
  const [playing, setPlaying] = useState(false)
  const [pageS, setPageS] = useState(0)
  const [span, setSpan] = useState<View>({ low: -info.rate / 2, high: info.rate / 2, from: 0, to: total })
  const [stereo, setStereo] = useState<Record<number, number>>({})
  const [about, setAbout] = useState<Record<number, About | null>>({})
  const [stations, setStations] = useState(readStations)
  const ids = useRef(1)
  /** Counts the changes given to the engine, and what it last took of each receiver. */
  const applied = useRef(0)
  const accepted = useRef(new Map<number, Receiver>())
  const player = useRef<Player | null>(null)
  const live = useRef(receivers)
  /** Sound is wanted, also while it is starting. */
  const wanted = useRef(false)
  live.current = receivers
  doing.current = { receivers, problem }
  const view = timePage(span, info.rate, total, sample, pageS)
  const center = segmentAt(info, sample).centerHz ?? first

  useEffect(() => {
    const p = new Player(engine, info.rate, total, why => {
      wanted.current = false
      setPlaying(false)
      setSample(p.position())
      setProblem(why)
    })
    player.current = p
    return () => { p.close(); player.current = null }
  }, [engine, info, total])

  useEffect(() => {
    if (!playing) return
    const timer = setInterval(() => {
      const p = player.current
      if (!p?.playing) return
      setSample(p.position())
      const events = p.due()
      setStereo(Object.fromEntries(live.current.filter(r => isStereo(r.mode)).map(r => [r.id, p.radio[r.id]?.stereo ?? -1])))
      setAbout(Object.fromEntries(live.current.filter(r => r.mode === "wfm").map(r => [r.id, readAbout(p.radio[r.id]?.station ?? "null")])))
      if (events.length > 0) setHeard(old => ({ ...old, ...Object.fromEntries(events.map(e => [e.id, e])) }))
    }, 100)
    return () => clearInterval(timer)
  }, [playing])

  const start = (at: number, list = receivers) => {
    setHeard({})
    setProblem("")
    wanted.current = true
    setPlaying(true)
    void player.current?.play(at >= total ? 0 : at, list)
  }
  const stop = () => {
    player.current?.stop()
    wanted.current = false
    setPlaying(false)
    setSample(player.current?.position() ?? 0)
  }
  const seek = (to: number) => {
    const at = Math.min(total, Math.max(0, Math.round(to)))
    setSample(at)
    if (playing) start(at)
    else player.current?.seek(at)
  }

  const put = (list: Receiver[]) => {
    live.current = list
    setReceivers(list)
  }
  /**
   * Show a new or changed receiver and give it to the engine. It goes back to
   * what it was if the engine refuses it. Of several quick changes only the
   * last starts the sound again.
   */
  const apply = async (r: Receiver) => {
    const mine = (applied.current += 1)
    const known = live.current.some(o => o.id === r.id)
    put(known ? live.current.map(o => (o.id === r.id ? r : o)) : [...live.current, r])
    try {
      await engine.set(r, center)
    } catch (e) {
      if (live.current.includes(r)) {
        const old = accepted.current.get(r.id)
        if (!old) setSelected(s => (s === r.id ? null : s))
        put(live.current.flatMap(o => (o !== r ? [o] : old ? [{ ...old, volume: r.volume, muted: r.muted }] : [])))
      }
      setProblem(`${kHz(r.dialHz)} kHz ${MODES[r.mode].name}: ${text(e)}.`)
      return
    }
    accepted.current.set(r.id, r)
    if (mine !== applied.current) return
    setProblem("")
    if (wanted.current) start(player.current?.position() ?? sample, live.current)
  }
  const add = (dialHz: number, mode: Mode = "am") => {
    const last = receivers.filter(r => r.mode === "wfm").at(-1)
    const r: Receiver = { id: ids.current, dialHz, widthHz: MODES[mode].widthHz, mode, squelch: false, blanker: false, reduceDb: 0, us75: last?.us75 ?? false, mono: last?.mono ?? false, volume: 0.5, muted: false }
    // Near an edge or in a narrow capture, start with what fits.
    const room = 2 * (info.rate / 2 - Math.abs(dialHz - center))
    if (mode !== "wfm") r.widthHz = Math.max(100, Math.min(r.widthHz, Math.floor(room / 100) * 100))
    ids.current += 1
    setSelected(r.id)
    void apply(r)
  }
  const change = (id: number, part: Partial<Receiver>) => {
    const old = live.current.find(r => r.id === id)
    if (!old) return
    const next = { ...old, ...part }
    if ("volume" in part || "muted" in part) {
      put(live.current.map(r => (r.id === id ? next : r)))
      player.current?.setVolumes(live.current)
    } else void apply(next)
  }
  const remove = (id: number) => {
    const list = live.current.filter(r => r.id !== id)
    engine.remove(id)
    accepted.current.delete(id)
    put(list)
    if (selected === id) setSelected(null)
    if (playing) start(player.current?.position() ?? sample, list)
  }
  const listenTo = (s: Station) => {
    const mode = isFm(s.hz) ? "wfm" : "am"
    tuneTo(s.hz, mode, mode === "wfm" ? MODES.wfm.widthHz : 8000)
  }
  const tuneTo = (dialHz: number, mode: Mode, widthHz: number) => {
    if (chosen) change(chosen.id, { dialHz, mode, widthHz })
    else add(dialHz, mode)
  }
  const keep = (list: Station[]) => {
    setStations(list)
    // Made-up stations stay out of the list on this device.
    if (open.signals.length === 0) saveStations(list)
  }
  const chosen = receivers.find(r => r.id === selected)
  const pick = (offset: number, at: number) => {
    const pickedCenter = segmentAt(info, at).centerHz ?? first
    if (pickedCenter !== center) {
      seek(at)
      setProblem(`The recording changes to ${kHz(pickedCenter)} kHz there. Playback moved to that point. Click again to tune.`)
      return
    }
    // Broadcast stations stand on whole tenths of a megahertz.
    const step = chosen?.mode === "wfm" ? 100_000 : 10
    const hz = Math.round((center + offset) / step) * step
    if (selected === null) add(hz)
    else change(selected, { dialHz: hz })
  }
  const toggle = useRef(() => {})
  toggle.current = () => { if (playing) stop(); else if (receivers.length > 0) start(sample) }
  useEffect(() => {
    const pressed = (e: KeyboardEvent) => {
      // A button that has the focus is pressed by Space.
      if (e.key !== " " || e.defaultPrevented || isTyping(e.target) || (e.target as Element).closest("button, input, summary, dialog")) return
      e.preventDefault()
      toggle.current()
    }
    window.addEventListener("keydown", pressed)
    return () => window.removeEventListener("keydown", pressed)
  }, [])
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
        <Waterfall engine={engine} info={info} total={total} view={view} centerHz={center} sample={sample}
          receivers={receivers} selected={selected} stations={stations} onPick={pick} onTune={to => { if (chosen) change(chosen.id, to) }} />
        <div className="flex flex-wrap items-center gap-3 text-sm">
          <Button size="sm" title={receivers.length === 0 ? "Tune a signal first" : "Play or pause (Space)"} onClick={() => (playing ? stop() : start(sample))} disabled={!playing && receivers.length === 0}>{playing ? "Pause" : "Play"}</Button>
          <Button size="sm" variant="outline" onClick={() => seek((player.current?.position() ?? sample) - 5 * info.rate)}>Back 5 s</Button>
          <input type="range" aria-label="Position in the recording" className="min-w-40 flex-1" min={0} max={total} step={Math.max(1, Math.round(info.rate / 10))} value={sample}
            aria-valuetext={`${elapsed(sample, info.rate)} of ${elapsed(total, info.rate)}`} onChange={e => seek(e.target.valueAsNumber)} />
          <span className="font-mono">{elapsed(sample, info.rate)}{utc && ` | ${utc}`}</span>
        </div>
        <div className="flex flex-wrap items-center gap-3 text-sm">
          <span className="text-muted">Waterfall</span>
          <Button size="sm" variant="outline" onClick={() => zoom(2)}>Zoom in</Button>
          <Button size="sm" variant="outline" onClick={() => zoom(0.5)}>Zoom out</Button>
          <label className="flex items-center gap-2">Time span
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
        {open.signals.length > 0 && (
          <ul aria-label="Signals in this sample" className="flex flex-col text-sm">
            {open.signals.map(s => (
              <li key={s.hz}>
                <button type="button" aria-pressed={s.hz === chosen?.dialHz} className="flex w-full justify-between gap-2 rounded px-2 py-1 text-left hover:bg-line/40" onClick={() => tuneTo(s.hz, s.mode, s.widthHz)}>
                  <span className="font-mono">{kHz(s.hz)} kHz {MODES[s.mode].name}</span>
                  <span className="text-right text-muted">{s.about}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
        {receivers.length === 0 && <p className="text-sm text-muted">Click a signal in the waterfall to hear it, or add a receiver and enter its frequency. You can listen to up to {MAX_RECEIVERS} at once.</p>}
        {receivers.map(r => (
          <ReceiverCard key={r.id} receiver={r} selected={r.id === selected} stereo={playing ? stereo[r.id] : undefined} heard={playing ? heard[r.id] : undefined} about={playing ? about[r.id] : undefined}
            onSelect={() => setSelected(r.id === selected ? null : r.id)} onChange={part => change(r.id, part)} onRemove={() => remove(r.id)} />
        ))}
        {receivers.length > 0 && <p className="text-xs text-muted">Turn noise reduction off for signals that you want to decode.</p>}
        {chosen && canLog(chosen.mode) && open.signals.length === 0 && <LogDraft key={`${chosen.id} ${chosen.dialHz} ${chosen.mode}`} receiver={chosen} utc={utc} from={open.name} />}
        <Stations open={open} center={center} sample={sample} stations={stations} tuned={chosen?.dialHz} onKeep={keep} onListen={listenTo} />
      </section>
    </main>
  )
}

/** Fill in a contact for a station that was heard, and save it for a logger. */
function LogDraft({ receiver: r, utc, from }: { receiver: Receiver; utc: string | null; from: string }) {
  const [shown, setShown] = useState(false)
  const [call, setCall] = useState("")
  const [when, setWhen] = useState("")
  const [report, setReport] = useState("")
  const [note, setNote] = useState("")
  const draft = { call: call.trim().toUpperCase(), hz: r.dialHz, mode: r.mode, utc: when.trim(), report, note }
  const why = whyNot(draft)
  const begin = () => {
    // The time at this place in the recording. It stays when playback goes on.
    setWhen(utc?.slice(0, 16) ?? "")
    setNote(`Heard in the recording ${from}`.slice(0, 200))
    setShown(true)
  }
  const save = () => {
    const url = URL.createObjectURL(new Blob([adif(draft)], { type: "text/plain" }))
    const link = document.createElement("a")
    link.href = url
    link.download = `${draft.call.replaceAll("/", "-")}-${draft.utc.replace(/[^0-9]/g, "")}.adi`
    link.click()
    setTimeout(() => URL.revokeObjectURL(url), 10_000)
  }
  if (!shown) return <div><Button size="sm" variant="outline" onClick={begin}>Log contact…</Button></div>
  const input = (label: string, value: string, set: (v: string) => void, most: number, className = "") => (
    <label className="flex items-center justify-between gap-2">{label}<input className={`${FIELD} min-w-0 w-52 ${className}`} maxLength={most} value={value} onChange={e => set(e.target.value)} /></label>
  )
  return (
    <section aria-label="Log contact" className="flex flex-col gap-2 rounded-md border border-line p-3 text-sm">
      <p className="font-mono">{kHz(r.dialHz)} kHz {MODES[r.mode].name}</p>
      {input("Call", call, setCall, 20, "font-mono uppercase")}
      {input("Date and time, UTC", when, setWhen, 16, "font-mono")}
      {input("Report sent", report, setReport, 10, "font-mono")}
      {input("Comment", note, setNote, 200)}
      <p className="text-muted">{why ?? "Saves an ADIF file that you can import into FathomLogger or another logging program."}</p>
      <div className="flex gap-2">
        <Button size="sm" disabled={why !== null} onClick={save}>Save ADIF…</Button>
        <Button size="sm" variant="ghost" onClick={() => setShown(false)}>Cancel</Button>
      </div>
    </section>
  )
}

/** Search what is around the place in the recording for broadcast stations. */
function Stations({ open, center, sample, stations, tuned, onKeep, onListen }: {
  open: Open; center: number; sample: number; stations: Station[]; tuned: number | undefined
  onKeep: (list: Station[]) => void; onListen: (s: Station) => void
}) {
  const { engine, info, total } = open
  const [band, setBand] = useState<Band>(isFm(center) ? "fm" : "am")
  const [done, setDone] = useState<[number, number] | null>(null)
  const [said, setSaid] = useState("")
  const run = useRef(0)
  useEffect(() => () => { run.current += 1 }, [])
  const low = center - info.rate / 2, high = center + info.rate / 2
  const here = stations.filter(s => s.hz >= low && s.hz <= high)
  const search = async () => {
    const mine = (run.current += 1)
    setSaid("")
    try {
      const wanted = await engine.scanSamples()
      if (mine !== run.current) return
      // From here on, or as late as this tuning still gives enough.
      const segment = segmentAt(info, sample)
      const end = Math.min(total, ...info.segments.filter(s => s.start > segment.start).map(s => s.start))
      if (end - segment.start < wanted) return setSaid(`The search needs ${elapsed(wanted, info.rate)} of recording on one frequency.`)
      const from = Math.max(segment.start, Math.min(sample, end - wanted))
      const places = await engine.scanStart(from, from + wanted, center, band)
      const found: Station[] = []
      for (let n = 1; ; n += 1) {
        setDone([Math.min(n, places), places])
        const text = await engine.scanStep()
        if (mine !== run.current) return
        if (!text) break
        const station = JSON.parse(text) as Station | null
        if (station) found.push(station)
      }
      setSaid(found.length === 0 ? "No stations found." : `${found.length} found.`)
      onKeep(merge(stations, found, low, high))
    } catch (e) {
      setSaid(text(e))
    } finally {
      if (mine === run.current) setDone(null)
    }
  }
  const cancel = () => {
    run.current += 1
    setDone(null)
    setSaid("Search canceled. The list has not changed.")
  }
  return (
    <section aria-label="Broadcast stations" className="flex flex-col gap-2 border-t border-line pt-3 text-sm">
      <h2 className="text-base font-medium">Broadcast stations</h2>
      <div className="flex flex-wrap items-center gap-2">
        <select className={`${FIELD} min-w-0 flex-1`} aria-label="Broadcast band and channel spacing" value={band} disabled={done !== null} onChange={e => setBand(e.target.value as Band)}>
          {Object.entries(BANDS).map(([id, b]) => <option key={id} value={id}>{b.name}</option>)}
        </select>
        <Button size="sm" variant="outline" onClick={() => (done ? cancel() : void search())}>{done ? "Cancel search" : "Search"}</Button>
      </div>
      <p role="status" className="text-muted">{done ? `Checking ${done[0]} of ${done[1]}` : said}</p>
      {here.length > 0 && (
        <ul className="flex max-h-64 flex-col overflow-y-auto">
          {here.map(s => (
            <li key={s.hz}>
              <button type="button" aria-pressed={s.hz === tuned} className={`flex w-full justify-between gap-2 rounded px-2 py-1 text-left hover:bg-line/40 ${s.hz === tuned ? "bg-line/60" : ""}`} onClick={() => onListen(s)}>
                <span className="font-mono">{stationName(s.hz)}</span>
                <span className="text-muted">{isFm(s.hz) ? (s.stereo ? "stereo, " : "mono, ") : s.atCenter ? "may be the receiver itself, " : ""}{Math.round(s.snrDb)} dB</span>
              </button>
            </li>
          ))}
        </ul>
      )}
      {here.length > 0 && <div><Button size="sm" variant="ghost" onClick={() => onKeep(merge(stations, [], low, high))}>Clear list for this range</Button></div>}
    </section>
  )
}

/** What the station sends about itself. */
function StationInfo({ about: a }: { about: About }) {
  return (
    <div className={`flex flex-col gap-1 border-t border-line pt-2 ${a.now ? "" : "text-muted"}`}>
      <p><strong className="font-medium">{title(a)}</strong>{a.kind && <span className="text-muted"> · {a.kind}</span>}{a.traffic && <span className="text-amber"> · Traffic news</span>}</p>
      {a.names.length > 1 && <p className="text-muted">Alternates: {a.names.join(" · ")}</p>}
      {a.text && <p className="break-words">{a.text}{!a.complete && <span className="text-muted"> (still receiving)</span>}</p>}
      {!a.now && <p className="text-xs">Signal too weak. Showing the last information received.</p>}
    </div>
  )
}

function ReceiverCard({ receiver: r, selected, stereo, heard, about, onSelect, onChange, onRemove }: {
  receiver: Receiver; selected: boolean; stereo: number | undefined; heard: Heard | undefined; about: About | null | undefined
  onSelect: () => void; onChange: (part: Partial<Receiver>) => void; onRemove: () => void
}) {
  const [freq, setFreq] = useState(kHz(r.dialHz))
  const [width, setWidth] = useState(String(r.widthHz))
  useEffect(() => setFreq(kHz(r.dialHz)), [r.dialHz])
  useEffect(() => setWidth(String(r.widthHz)), [r.widthHz])
  const name = `Receiver ${r.id}`
  const state = heard?.state === "outside" ? "Not covered by this part of the recording"
    : isStereo(r.mode) ? (stereo === undefined ? "" : stereo < 0 ? "Mono station" : r.mono ? "Stereo station, playing in mono" : stereo < 0.05 ? "Stereo station, too weak for stereo" : `Stereo, ${Math.round(100 * stereo)}%`)
    : !r.squelch ? "" : heard?.state === "open" ? `Signal, ${Math.round(heard.snrDb ?? 0)} dB above the noise` : "Waiting for a signal"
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
        {/* A field and its unit stay on one line. */}
        {r.mode !== "wfm" && <span className="flex items-center gap-2"><input className={`${FIELD} w-16 font-mono`} aria-label={`${name} bandwidth in Hz`} value={width} inputMode="numeric" onChange={e => setWidth(e.target.value)}
          onBlur={widen} onKeyDown={e => e.key === "Enter" && widen()} />
        <span>Hz</span></span>}
      </div>
      {isStereo(r.mode) ? (
        <>
          <div className="flex flex-wrap items-center gap-3">
            {r.mode === "wfm" && <label className="flex items-center gap-2">De-emphasis
              <select className={FIELD} value={r.us75 ? 75 : 50} onChange={e => onChange({ us75: e.target.value === "75" })}>
                <option value={50}>50 µs (most countries)</option>
                <option value={75}>75 µs (Americas, South Korea)</option>
              </select>
            </label>}
            <label className="flex items-center gap-1"><input type="checkbox" checked={r.mono} onChange={e => onChange({ mono: e.target.checked })} /> Mono</label>
          </div>
          {about && <StationInfo about={about} />}
        </>
      ) : <div className="flex flex-wrap items-center gap-3">
        <label className="flex items-center gap-1"><input type="checkbox" checked={r.squelch} onChange={e => onChange({ squelch: e.target.checked })} /> Squelch</label>
        <label className="flex items-center gap-1"><input type="checkbox" checked={r.blanker} onChange={e => onChange({ blanker: e.target.checked })} /> Noise blanker (NB)</label>
        <label className="flex items-center gap-1"><input type="checkbox" checked={r.reduceDb > 0} onChange={e => onChange({ reduceDb: e.target.checked ? 12 : 0 })} /> Noise reduction (NR)</label>
      </div>}
      <div className="flex flex-wrap items-center gap-3">
        <label className="flex items-center gap-2">Volume <input type="range" className="w-28" min={0} max={1} step={0.05} value={r.volume} onChange={e => onChange({ volume: e.target.valueAsNumber })} /></label>
        <label className="flex items-center gap-1"><input type="checkbox" checked={r.muted} onChange={e => onChange({ muted: e.target.checked })} /> Mute</label>
      </div>
      <div className="flex items-center gap-2">
        <Button size="sm" variant="outline" aria-pressed={selected} title="Clicks and arrow keys on the waterfall tune the selected receiver" onClick={onSelect}>{selected ? "Selected for tuning" : "Select for tuning"}</Button>
        <Button size="sm" variant="ghost" onClick={onRemove}>Remove receiver</Button>
      </div>
      {state && <p className="text-muted">{state}</p>}
    </fieldset>
  )
}
