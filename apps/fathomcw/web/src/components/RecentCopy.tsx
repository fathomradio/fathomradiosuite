import { Button } from "@fathom/ui"
import { X } from "lucide-react"
import { Fragment, useEffect, useRef, useState } from "react"
import { FILTER_WIDTHS, KEEP_MINUTES, recentRows, type Clip, type RecentRow } from "../recent"
import { rfHz } from "../tune"
import type { Analysis, Channel } from "../types"
import { conversation, twoSides } from "../conversation"
import { styleName } from "../keying"
import { ConversationView } from "./ConversationView"
import { Field, inputClass } from "./Drawer"
import { KeyingView } from "./KeyingView"
import { useDialogFocus } from "./use-dialog-focus"

export type RecentOptions = { copies: number; masterText: string; iqBalance: boolean }
/** Same span the station list uses to call two traces one station, and a little more. */
const NEAR_HZ = 200

/** Copies clips on a worker of its own, so live decoding never waits. */
function copyClip(worker: Worker, id: number, clip: Clip, sensitivity: number, options: RecentOptions, onDone: (share: number) => void): Promise<Analysis | null> {
  return new Promise((resolve, reject) => {
    worker.onerror = () => reject(new Error("The decoder stopped."))
    worker.onmessage = (event: MessageEvent<{ kind: string; analysis?: Analysis; message?: string; doneSeconds?: number; totalSeconds?: number }>) => {
      const msg = event.data
      if (msg.kind === "progress") onDone(msg.totalSeconds ? (msg.doneSeconds ?? 0) / msg.totalSeconds : 0)
      else if (msg.kind === "done") resolve(msg.analysis ?? null)
      else if (msg.message === "The recording produced no audio.") resolve(null)
      else reject(new Error(msg.message ?? "Could not copy that."))
    }
    const { tune } = clip
    worker.postMessage({
      kind: "file", id, bytes: clip.wav, hint: clip.iq ? "wav-iq" : "wav", sampleRate: clip.sampleRate, dialKhz: tune.dialKhz,
      pitchHz: tune.pitchHz, sideband: tune.sideband, dialReference: tune.dialReference, sensitivity,
      copies: options.copies, masterCopies: 1, masterText: options.masterText, iqBalance: options.iqBalance, keying: true, hold: true,
    }, [clip.wav.buffer])
  })
}

/** One signal of a clip that `worker` holds, through a filter of the operator's choice. */
type Filtered = { widthHz: number; text: string | null; error?: string }

let filterJobs = 0
function copyFiltered(worker: Worker, clip: number, frequencyHz: number, widthHz: number): Promise<Channel | null> {
  const id = ++filterJobs
  return new Promise((resolve, reject) => {
    const onMessage = (event: MessageEvent<{ kind: string; id: number; channel?: Channel | null; message?: string }>) => {
      const { kind, id: of, channel, message } = event.data
      if (kind !== "filtered" || of !== id) return
      worker.removeEventListener("message", onMessage)
      if (message) reject(new Error(message))
      else resolve(channel ?? null)
    }
    worker.addEventListener("message", onMessage)
    worker.postMessage({ kind: "filter", id, of: clip, frequencyHz, widthHz })
  })
}

const clock = (ms: number) => `${new Date(ms).toISOString().slice(11, 19)}Z`
const spanName = (seconds: number) => (seconds < 60 ? `${seconds} s` : `${seconds / 60} min`)

/** Copy the last minutes of the live input again. Results stay in this window. */
export function RecentCopy({ kept, clips, keep, onKeep, liveCalls, followedHz, options, onClose }: {
  /** Seconds held now. */
  kept: () => number
  clips: (seconds: number) => Clip[] | Promise<{ clips: Clip[]; iqBalance: boolean }>
  keep: number
  /** Absent when a listener keeps the audio: how much is set where it runs. */
  onKeep?: (minutes: number) => void
  liveCalls: ReadonlySet<string>
  followedHz: number | null
  options: RecentOptions
  onClose: () => void
}) {
  const dialogRef = useRef<HTMLElement>(null)
  const worker = useRef<Worker | null>(null)
  const [seconds, setSeconds] = useState(60)
  const [sensitivity, setSensitivity] = useState(1)
  const [near, setNear] = useState(false)
  const [held, setHeld] = useState(kept)
  const [progress, setProgress] = useState<number | null>(null)
  const [result, setResult] = useState<{ rows: (RecentRow & { clip: number })[]; from: number; to: number; dials: number[] } | null>(null)
  const [error, setError] = useState("")
  /** The row whose keying is open. */
  const [shown, setShown] = useState<string | null>(null)
  /** Rows that were copied with a filter of the operator's choice, by key. A null text is still being copied. */
  const [filtered, setFiltered] = useState<Record<string, Filtered>>({})
  useDialogFocus(true, dialogRef)

  useEffect(() => {
    const timer = window.setInterval(() => setHeld(kept()), 1000)
    return () => window.clearInterval(timer)
  }, [kept])
  useEffect(() => () => worker.current?.terminate(), [])
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return
      event.stopPropagation()
      onClose()
    }
    window.addEventListener("keydown", onKey, true)
    return () => window.removeEventListener("keydown", onKey, true)
  }, [onClose])

  const stop = () => {
    worker.current?.terminate()
    worker.current = null
    setProgress(null)
  }
  const copy = async () => {
    stop()
    setError("")
    setResult(null)
    setFiltered({})
    const mine = new Worker(new URL("../decode.worker.ts", import.meta.url), { type: "module" })
    worker.current = mine
    setProgress(0)
    let list: Clip[]
    let iqBalance = options.iqBalance
    try {
      const got = await clips(seconds)
      list = Array.isArray(got) ? got : got.clips
      if (!Array.isArray(got)) iqBalance = got.iqBalance
    } catch (err) {
      if (worker.current !== mine) return
      stop()
      return setError(err instanceof Error ? err.message : String(err))
    }
    if (worker.current !== mine) return
    if (list.length === 0) {
      stop()
      return setError("There is no recent audio yet.")
    }
    // Read before the audio is handed over.
    const from = Math.min(...list.map((clip) => clip.startMs))
    const to = Math.max(...list.map((clip) => clip.startMs + clip.seconds * 1000))
    const dials = list.map((clip) => clip.tune.dialKhz).filter((khz, n, all) => khz !== all[n - 1])
    try {
      const rows: (RecentRow & { clip: number })[] = []
      for (const [n, clip] of list.entries()) {
        const analysis = await copyClip(mine, n + 1, clip, sensitivity, { ...options, iqBalance }, (share) => setProgress((n + share) / list.length))
        if (worker.current !== mine) return
        if (analysis) rows.push(...recentRows(clip, analysis.channels, analysis.spots, (hz) => rfHz(clip.tune.dialKhz * 1000, hz, { ...clip.tune, iq: clip.iq })).map((row) => ({ ...row, clip: n + 1 })))
      }
      setResult({ rows, from, to, dials })
      // The worker stays, with the audio, for another filter.
      setProgress(null)
    } catch (err) {
      if (worker.current !== mine) return
      setError(err instanceof Error ? err.message : String(err))
      stop()
    }
  }
  const filter = async (row: RecentRow & { clip: number }, widthHz: number) => {
    const mine = worker.current
    if (!mine) return
    const put = (now: Filtered) => setFiltered((old) => ({ ...old, [row.key]: now }))
    if (widthHz === 0) return setFiltered((old) => Object.fromEntries(Object.entries(old).filter(([key]) => key !== row.key)))
    put({ widthHz, text: null })
    let done: Filtered
    try {
      done = { widthHz, text: (await copyFiltered(mine, row.clip, row.offsetHz, widthHz))?.text.trim() ?? "" }
    } catch (err) {
      done = { widthHz, text: "", error: err instanceof Error ? err.message : String(err) }
    }
    // Not over a later choice, nor over another copy.
    if (worker.current === mine) setFiltered((old) => (old[row.key]?.widthHz === widthHz ? { ...old, [row.key]: done } : old))
  }

  const rows = result?.rows.filter((row) => !near || followedHz === null || Math.abs(row.rfHz - followedHz) <= NEAR_HZ) ?? []
  const tracks = result?.rows.map((row) => ({ id: row.key, call: row.calls[0] ?? "", rfHz: row.rfHz, chars: row.chars })) ?? []
  const toggle = (key: string) => setShown((old) => (old === key ? null : key))
  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/50 p-2 sm:p-4">
      <section ref={dialogRef} role="dialog" aria-modal="true" tabIndex={-1} aria-label="Copy again" className="flex max-h-full w-full max-w-4xl flex-col gap-2 overflow-auto rounded-lg border border-line bg-abyss p-4 text-sm shadow-2xl">
        <div className="flex items-center">
          <h2 className="font-semibold">Copy again</h2>
          <button type="button" className="ml-auto rounded-md p-1 text-muted hover:text-ink" aria-label="Close copy again" onClick={onClose}><X size={18} /></button>
        </div>
        <p className="text-xs text-muted">Decodes audio you already received, while Live carries on. This is a replay: nothing here is spotted, reported or sent.</p>
        <Field label="Audio" hint={keep === 0 ? (onKeep ? "Keeping is off." : "The listener keeps no audio. Start it with --keep-minutes 2.") : `${Math.floor(held)} s held. A high I/Q rate holds less.`}>
          <select className={inputClass} aria-label="How far back" value={seconds} onChange={(e) => setSeconds(Number(e.target.value))}>
            {[30, 60, 120, 300, 600].filter((s) => s <= Math.max(60, keep * 60)).map((s) => <option key={s} value={s}>Last {spanName(s)}</option>)}
          </select>
          {onKeep ? <><span>Keep</span>
          <select className={inputClass} aria-label="Audio to keep" value={keep} onChange={(e) => { onKeep(Number(e.target.value)); setSeconds((s) => Math.min(s, Math.max(60, Number(e.target.value) * 60))) }}>
            {KEEP_MINUTES.map((m) => <option key={m} value={m}>{m === 0 ? "nothing" : `${m} min`}</option>)}
          </select></> : null}
        </Field>
        <Field label="Signals">
          <select className={inputClass} aria-label="Signals to copy" value={sensitivity} onChange={(e) => setSensitivity(Number(e.target.value))}>
            <option value={1}>Normal</option>
            <option value={2}>Weaker too, with more errors</option>
          </select>
          {followedHz !== null ? <label className="flex items-center gap-1"><input type="checkbox" checked={near} onChange={(e) => setNear(e.target.checked)} /> Only within {NEAR_HZ} Hz of the followed station</label> : null}
        </Field>
        <div className="flex items-center gap-3">
          {progress === null ? <Button size="sm" disabled={held < 1} onClick={() => void copy()}>Copy again</Button> : <Button size="sm" onClick={stop}>Stop</Button>}
          {progress !== null ? <span role="status">Copying, {Math.round(progress * 100)}%</span> : null}
        </div>
        {error ? <p role="alert" className="text-amber">{error}</p> : null}
        {result ? (
          <section aria-label="Replay results" className="min-w-0">
            <p role="status">Replay of {clock(result.from)} to {clock(result.to)} on {result.dials.map((khz) => khz.toFixed(1)).join(", ")} kHz: {rows.length === 0 ? "nothing copied." : `${rows.length} ${rows.length === 1 ? "signal" : "signals"}.`}</p>
            {rows.length > 0 ? (
              <div className="overflow-x-auto">
                <table className="w-full text-left">
                  <thead className="text-xs text-muted"><tr><th className="pr-3">UTC</th><th className="pr-3">kHz</th><th className="pr-3">Call</th><th className="pr-3">WPM</th><th className="pr-3">dB</th><th className="pr-3">Filter</th><th>Copy</th></tr></thead>
                  <tbody>
                    {rows.map((row) => {
                      const overs = conversation(tracks, row.key)
                      const other = filtered[row.key]
                      return (
                      <Fragment key={row.key}>
                      <tr className="border-t border-line/60 align-top">
                        <td className="py-1 pr-3 font-mono">{clock(row.atMs)}</td>
                        <td className="py-1 pr-3 font-mono">{(row.rfHz / 1000).toFixed(2)}</td>
                        <td className="py-1 pr-3 font-mono">{row.calls.map((call) => <span key={call} className="block">{call}{liveCalls.has(call) ? "" : <span className="ml-1 text-xs text-amber">not spotted live</span>}</span>)}</td>
                        <td className="py-1 pr-3 font-mono">{Math.round(row.wpm)}</td>
                        <td className="py-1 pr-3 font-mono">{Math.round(row.snrDb)}</td>
                        <td className="py-1 pr-3">
                          <select className="rounded-md border border-line bg-panel text-xs" title="Copy this signal again through a filter of this width" aria-label={`Filter for ${(row.rfHz / 1000).toFixed(2)} kHz`} value={other?.widthHz ?? 0} onChange={(e) => void filter(row, Number(e.target.value))}>
                            <option value={0}>Automatic</option>
                            {FILTER_WIDTHS.map((hz) => <option key={hz} value={hz}>{hz} Hz</option>)}
                          </select>
                        </td>
                        <td className="py-1 font-mono">{row.text}{row.keying ? <button type="button" className="ml-2 font-sans text-xs text-muted underline hover:text-ink" aria-expanded={shown === row.key} onClick={() => toggle(row.key)}>Keying{styleName(row.keying) ? `: ${styleName(row.keying)}` : ""}</button> : null}
                          {twoSides(overs) ? <button type="button" className="ml-2 font-sans text-xs text-muted underline hover:text-ink" aria-expanded={shown === `talk ${row.key}`} onClick={() => toggle(`talk ${row.key}`)}>Conversation</button> : null}
                          {other ? <p role="status" className="mt-1 border-l-2 border-line pl-2"><span className="font-sans text-xs text-muted">At {other.widthHz} Hz: </span>{other.text ? other.text : <span className="font-sans text-xs text-muted">{other.text === null ? "copying…" : other.error ?? "nothing copied."}</span>}</p> : null}</td>
                      </tr>
                      {shown === row.key && row.keying ? <tr><td colSpan={7} className="pb-3"><KeyingView keying={row.keying} /></td></tr> : null}
                      {shown === `talk ${row.key}` ? <tr><td colSpan={7} className="pb-3"><ConversationView overs={overs} clock={clock} /></td></tr> : null}
                      </Fragment>
                      )
                    })}
                  </tbody>
                </table>
              </div>
            ) : null}
          </section>
        ) : null}
      </section>
    </div>
  )
}
