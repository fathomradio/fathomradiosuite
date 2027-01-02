import { Button } from "@fathom/ui"
import { useCallback, useEffect, useState } from "react"

import type { Backend, ContestSetup, QtcSeries, QtcView } from "./api.ts"
import { onlyWay, QTC_SERIES, qtcText, seriesHeard, seriesLine, typedQtcs } from "./qtc.ts"

/**
 * QTCs of the WAE DX Contest: reports of earlier contacts, sent or taken in
 * series of ten at most. Every button sends one message and nothing goes out
 * by itself.
 */
export function QtcPanel({ backend, contest, call: at, freqHz, mode, field, onSend, onStop, onSaid }: {
  backend: Backend
  contest: ContestSetup
  /** The station on the entry line. */
  call: string
  freqHz: number | null
  mode: string
  field: string
  /** Sends one message in Morse. Null when the mode is not CW. */
  onSend: ((text: string) => void) | null
  onStop: () => void
  onSaid: (said: string) => void
}) {
  const [call, setCall] = useState(at)
  const [view, setView] = useState<QtcView | null>(null)
  const [way, setWay] = useState<"send" | "take">("send")
  const [count, setCount] = useState(QTC_SERIES)
  const [heard, setHeard] = useState("")
  const [text, setText] = useState("")
  /** The series being corrected, or null for a new one. */
  const [fixing, setFixing] = useState<QtcSeries | null>(null)
  const [deleting, setDeleting] = useState<number | null>(null)
  const [problem, setProblem] = useState("")
  const [busy, setBusy] = useState(false)

  const load = useCallback(async () => {
    try {
      const next = await backend.contestQtcs(contest, call)
      setView(next)
      return next
    } catch (e) {
      setProblem(String(e))
      return null
    }
  }, [backend, contest, call])
  useEffect(() => {
    let live = true
    backend.contestQtcs(contest, call).then(
      (next) => {
        if (!live) return
        setView(next)
        const only = onlyWay(next)
        if (only && !fixing) setWay(only)
      },
      (e) => live && setProblem(String(e)),
    )
    return () => {
      live = false
    }
  }, [backend, contest, call, fixing])

  const offered = view?.offer.slice(0, count) ?? []
  const typing = way === "take" || fixing !== null
  const typed = typedQtcs(text)
  const told = seriesHeard(heard)
  const refused = fixing ? null : way === "send" ? view?.noSending : view?.noTaking
  const ready = call.trim() !== "" && !refused && !busy && (typing ? told !== null && typed.length === told.count : offered.length > 0)

  const clear = () => {
    setHeard("")
    setText("")
    setFixing(null)
    setCount(QTC_SERIES)
  }
  const save = async () => {
    if (!view || !ready) return
    setBusy(true)
    try {
      const said = await backend.saveQtc(contest, {
        id: fixing?.id ?? 0,
        call,
        sent: way === "send",
        freqHz,
        mode,
        number: typing ? told!.number : view.next,
        lines: typing ? text : offered.map(qtcText).join("\n"),
      })
      setProblem("")
      clear()
      onSaid(said)
      await load()
    } catch (e) {
      setProblem(String(e))
    }
    setBusy(false)
  }
  const correct = (s: QtcSeries) => {
    setFixing(s)
    setCall(s.call)
    setWay(s.sent ? "send" : "take")
    setHeard(`${s.number}/${s.lines.length}`)
    setText(s.lines.map(qtcText).join("\n"))
    setProblem("")
  }
  const remove = async (id: number) => {
    try {
      await backend.deleteQtc(id)
      setDeleting(null)
      if (fixing?.id === id) clear()
      onSaid("QTC series deleted")
      await load()
    } catch (e) {
      setProblem(String(e))
    }
  }
  const morse = (words: string, says = words) => (
    <Button key={says} type="button" size="sm" variant="outline" className="font-mono" title={`Send ${words}`} onClick={() => onSend?.(words)}>{says}</Button>
  )

  return (
    <div className="flex flex-col gap-3 text-sm">
      <form
        className="flex flex-col gap-3"
        // Enter in a field logs nothing: a series is logged by its button.
        onSubmit={(e) => e.preventDefault()}
      >
        <div className="flex flex-wrap items-end gap-3">
          <label className="flex flex-col gap-1 text-xs text-muted">
            Station
            <input name="qtc-call" className={`${field} w-32 uppercase`} value={call} onChange={(e) => setCall(e.target.value.toUpperCase())} />
          </label>
          <fieldset className="flex h-8 items-center gap-3" disabled={fixing !== null}>
            <legend className="sr-only">Way</legend>
            {(["send", "take"] as const).map((w) => (
              <label key={w} className="flex items-center gap-1">
                <input type="radio" name="qtc-way" checked={way === w} onChange={() => setWay(w)} />
                {w === "send" ? "Send" : "Take"}
              </label>
            ))}
          </fieldset>
          {view && call.trim() && <span className="flex h-8 items-center text-muted">{view.left} more with {call.trim()}</span>}
        </div>
        {refused && <p className="text-amber">{refused}</p>}
        {fixing && <p className="text-muted">Correcting {seriesLine(fixing)}. It keeps its time, band and mode.</p>}
        {!typing && !refused && view && (
          offered.length === 0 ? <p className="text-muted">{view.left === 0 ? "No more QTCs go to this station." : "No contact with a number is left to report."}</p> : (
            <>
              <div className="flex flex-wrap items-center gap-3">
                <span className="font-mono text-lg">QTC {view.next}/{offered.length}</span>
                <label className="flex items-center gap-1 text-xs text-muted">
                  How many
                  <select className={`${field} w-16`} value={offered.length} onChange={(e) => setCount(Number(e.target.value))}>
                    {view.offer.map((_, i) => <option key={i} value={i + 1}>{i + 1}</option>)}
                  </select>
                </label>
                {onSend && morse(`QTC ${view.next}/${offered.length}`, "Send the header")}
                {onSend && morse("QRV?")}
                {onSend && <Button type="button" size="sm" variant="ghost" onClick={onStop}>Stop</Button>}
              </div>
              <ol className="flex flex-col gap-1">
                {offered.map((l) => (
                  <li key={qtcText(l)} className="flex items-center gap-3 font-mono text-base">
                    {onSend && <Button type="button" size="sm" variant="outline" aria-label={`Send ${qtcText(l)}`} onClick={() => onSend(qtcText(l))}>Send</Button>}
                    <span>{l.time}</span><span className="w-32">{l.call}</span><span>{l.number}</span>
                  </li>
                ))}
              </ol>
            </>
          )
        )}
        {typing && !refused && (
          <>
            <label className="flex w-32 flex-col gap-1 text-xs text-muted">
              Series, such as 3/7
              <input name="qtc-series" className={field} value={heard} onChange={(e) => setHeard(e.target.value)} />
            </label>
            {onSend && way === "take" && (
              <div className="flex flex-wrap gap-2">
                {["QRV", "R", "AGN?", "QSL"].map((w) => morse(w))}
                <Button type="button" size="sm" variant="ghost" onClick={onStop}>Stop</Button>
              </div>
            )}
            <label className="flex flex-col gap-1 text-xs text-muted">
              One QTC on each line: time, call and number. Two figures are enough for a time in the same hour.
              <textarea name="qtc-lines" className={`${field} h-56 font-mono text-base uppercase`} spellCheck={false} value={text} onChange={(e) => setText(e.target.value)} />
            </label>
            {told && typed.length !== told.count && <p className="text-muted">{typed.length} of {told.count} are here.</p>}
          </>
        )}
        {problem && <p role="alert" className="text-amber">{problem}</p>}
        <div className="flex gap-2">
          <Button type="button" size="sm" disabled={!ready} onClick={() => void save()}>{fixing ? "Save the correction" : way === "send" ? "Log as sent" : "Log as taken"}</Button>
          {fixing && <Button type="button" size="sm" variant="ghost" onClick={clear}>Cancel</Button>}
        </div>
      </form>
      {view && view.series.length > 0 && (
        <section aria-label="Series so far" className="border-t border-line pt-3">
          <h3 className="mb-1 font-medium">Series so far</h3>
          <ul className="flex flex-col gap-1">
            {view.series.map((s) => (
              <li key={s.id} className="flex flex-wrap items-center gap-2 font-mono text-xs">
                <span title={s.lines.map(qtcText).join("\n")}>{seriesLine(s)}</span>
                <Button size="sm" variant="ghost" onClick={() => correct(s)}>Correct</Button>
                {deleting === s.id
                  ? <><Button size="sm" variant="outline" onClick={() => void remove(s.id)}>Delete QTC series</Button><Button size="sm" variant="ghost" onClick={() => setDeleting(null)}>Cancel</Button></>
                  : <Button size="sm" variant="ghost" onClick={() => setDeleting(s.id)}>Delete…</Button>}
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  )
}
