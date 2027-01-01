import { Button, RadioPicker } from "@fathom/ui"
import { X } from "lucide-react"
import { useCallback, useEffect, useRef, useState } from "react"
import { useSyncRef } from "../latest-ref"
import { sendFromPage } from "../page-send"
import { tauriInvoke } from "../rig-client"
import { chooseRadio, lookAtRadios } from "../radios"
import { fillMemory, modeProblem, readSend, SEND_KEY, SEND_LIMITS, type SendSettings, type SendStatus } from "../send"
import { splitText, type Split } from "../split"
import { Field, inputClass } from "./Drawer"
import { NumberInput } from "./NumberInput"

const POLL_MS = 150
/** On a listener's page each look is a request, and also says the page is still there. */
const PAGE_POLL_MS = 500
const say = (err: unknown) => (err instanceof Error ? err.message : String(err))

function load() {
  try {
    return readSend(localStorage.getItem(SEND_KEY))
  } catch {
    return readSend(null)
  }
}

/** Runs one command in the desktop shell, or at the listener that serves this page. */
async function shell(command: string, args?: object) {
  return (tauriInvoke() ?? sendFromPage)(command, args)
}

/** Transmit Morse through Fathom Station. The keyer lives as long as this panel and starts unarmed every time. */
export function SendPanel({ onPage, split, call, myCall, rigMode, onClose }: { /** Served by a listener, where the operator sets the sound output and its level. */ onPage: boolean; /** Of the followed station. */ split: Split | null; call: string; myCall: string; rigMode: string | null; onClose: () => void }) {
  const [settings, setSettings] = useState(load)
  const [status, setStatus] = useState<SendStatus | null>(null)
  const [outputs, setOutputs] = useState<string[]>([])
  const [ports, setPorts] = useState<string[]>([])
  const [typed, setTyped] = useState("")
  const [error, setError] = useState("")
  const [setup, setSetup] = useState(false)
  const box = useRef<HTMLInputElement>(null)
  const { output, keyPort, keyLine, pitchHz, level, leadMs, tailMs, maxKeyS, charWpm, overallWpm, memories } = settings
  const speed = useRef({ charWpm, overallWpm })

  const run = useCallback((command: string, args?: object) => {
    setError("")
    shell(command, args).catch((err: unknown) => setError(say(err)))
  }, [])

  useEffect(() => {
    try {
      localStorage.setItem(SEND_KEY, JSON.stringify(settings))
    } catch {
      // Storage refused: the settings last until the page closes.
    }
  }, [settings])

  useEffect(() => {
    if (onPage) return
    shell("send_outputs").then((names) => setOutputs(names as string[]), (err: unknown) => setError(say(err)))
    shell("send_key_ports").then((names) => setPorts(names as string[]), (err: unknown) => setError(say(err)))
  }, [onPage])

  // These settings belong to the keyer as it starts, so a change makes a new
  // one, unarmed. Opening waits for the last close.
  const last = useRef<Promise<unknown>>(Promise.resolve())
  useEffect(() => {
    let gone = false
    let timer = 0
    last.current = last.current.then(() => shell("send_open", { settings: { output, keyPort, keyLine, pitchHz, level, leadMs, tailMs, maxKeyS, ...speed.current } })).catch((err: unknown) => { if (!gone) setError(say(err)) })
    const poll = async () => {
      try {
        const next = (await shell("send_status")) as SendStatus
        if (!gone) setStatus(next)
      } catch (err) {
        if (!gone) setError(say(err))
      }
      if (!gone) timer = window.setTimeout(() => void poll(), onPage ? PAGE_POLL_MS : POLL_MS)
    }
    void last.current.then(poll)
    return () => {
      gone = true
      window.clearTimeout(timer)
      setStatus(null)
      last.current = last.current.then(() => shell("send_close")).catch(() => {})
    }
  }, [onPage, output, keyPort, keyLine, pitchHz, level, leadMs, tailMs, maxKeyS])

  const setSpeed = (part: Partial<Pick<SendSettings, "charWpm" | "overallWpm">>) => {
    const next = { charWpm, overallWpm, ...part }
    // The usual case is one speed for both.
    if (part.charWpm && overallWpm === charWpm) next.overallWpm = part.charWpm
    next.overallWpm = Math.min(next.overallWpm, next.charWpm)
    speed.current = next
    setSettings((old) => ({ ...old, ...next }))
    run("send_speed", next)
  }
  const send = (text: string, label: string) => {
    if (text.trim()) run("send_text", { text: text.trim(), label })
  }
  const sendMemory = (index: number) => {
    const filled = fillMemory(memories[index], call, myCall)
    if ("error" in filled) setError(filled.error)
    else send(filled.text, `F${index + 1}`)
  }
  const active = status !== null && (status.sending !== null || status.waiting > 0)

  const onKey = (event: KeyboardEvent) => {
    if (event.key === "Escape" && active) {
      event.preventDefault()
      event.stopPropagation()
      run("send_stop")
      return
    }
    const index = ["F1", "F2", "F3", "F4", "F5", "F6"].indexOf(event.key)
    if (index < 0 || event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return
    // F5 would also reload the page.
    event.preventDefault()
    if (!event.repeat) sendMemory(index)
  }
  const keyRef = useRef(onKey)
  useSyncRef(keyRef, onKey)
  useEffect(() => {
    const listen = (event: KeyboardEvent) => keyRef.current(event)
    window.addEventListener("keydown", listen, true)
    return () => window.removeEventListener("keydown", listen, true)
  }, [])

  const armed = status?.armed ?? false
  const wrongMode = onPage ? modeProblem(rigMode, true) && modeProblem(rigMode) : modeProblem(rigMode, !!keyPort)
  const lines = status?.lines ?? []
  return (
    <section aria-label="Send CW" className={`flex flex-col gap-2 border-b px-4 py-2 text-sm ${armed ? "border-amber bg-amber/10" : "border-line bg-panel/60"}`}>
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" variant={armed ? "default" : "outline"} aria-pressed={armed} disabled={!status?.open} onClick={() => run("send_arm", { on: !armed, ...speed.current })}>{armed ? "Stop transmitting" : "Allow transmitting"}</Button>
        <form className="flex min-w-48 flex-1 gap-2" onSubmit={(event) => {
          event.preventDefault()
          if (!armed) return setError("Press Allow transmitting first. Your text is still here.")
          send(typed, "")
          setTyped("")
          box.current?.focus()
        }}>
          <input ref={box} className={`${inputClass} w-full font-mono`} aria-label="Text to send" placeholder="Type your text. Enter transmits it, Esc stops" maxLength={200} autoComplete="off" spellCheck={false} value={typed} onChange={(e) => setTyped(e.target.value)} />
          <Button size="sm" type="submit" disabled={!typed.trim()}>Transmit</Button>
        </form>
        <Button size="sm" variant="outline" disabled={!active} onClick={() => run("send_stop")}>Stop</Button>
        <NumberInput label="Sending speed" value={charWpm} min={SEND_LIMITS.charWpm[0]} max={SEND_LIMITS.charWpm[1]} className="w-14" onCommit={(value) => setSpeed({ charWpm: value })} />
        <span className="text-xs text-muted">WPM</span>
        <Button size="sm" variant="ghost" aria-expanded={setup} onClick={() => setSetup((open) => !open)}>Set up</Button>
        <button type="button" className="rounded-md p-1 text-muted hover:text-ink" aria-label="Close the transmit panel" title="Close, and stop transmitting at once" onClick={onClose}><X size={18} /></button>
      </div>
      <div className="flex flex-wrap items-center gap-1">
        {memories.map((memory, i) => memory ? (
          <Button key={i} size="sm" variant="outline" className="max-w-56 truncate font-mono" title={memory} onClick={() => sendMemory(i)}>{`F${i + 1} ${memory}`}</Button>
        ) : null)}
      </div>
      <p role="status">
        {status?.sending ? <strong>Transmitting: {status.sending}</strong> : armed ? `Transmitting is allowed. Messages from this ${onPage ? "page" : "panel and from other Fathom apps"} go on the air.` : "Transmitting is not allowed. Nothing goes on the air."}
        {status && status.waiting > 0 ? ` ${status.waiting} waiting.` : ""}
        {status && status.station && !status.connected ? ` Station: ${status.station}.` : ""}
      </p>
      {wrongMode ? <p className="text-amber">{wrongMode}</p> : null}
      {split ? <p role="status" className="text-amber">{splitText(split)} This panel does not set the split of your radio.</p> : null}
      {error ? <p role="alert" className="text-amber">{error}</p> : null}
      {lines.length > 0 ? <p className="truncate text-xs text-muted" title={lines.slice(-10).join("\n")}>Last: {lines[lines.length - 1]}</p> : null}
      {setup ? (
        <div className="max-w-2xl border-t border-line pt-2">
          {onPage ? <p className="text-xs text-muted">The sound output, its level and the time limit are set at the listener. Closing this page, or losing contact with the listener for 3 seconds, stops at once, and transmitting has to be allowed again.</p> : <>
          <p className="text-xs text-muted">Needs Fathom Station with transmitting allowed, and a radio either in USB with this computer's sound as its audio input, or in CW with a serial line at its key jack. Try it into a dummy load first. After a change below, allow transmitting again.</p>
          <RadioPicker className="my-2" field={`${inputClass} max-w-full`} look={lookAtRadios} choose={chooseRadio} disabled={status?.armed} />
          <Field label="Key jack" hint="A raised line closes the key. Use a port with nothing else on it. A port may raise its lines for a moment when you press Allow transmitting, so try it first with the radio's break-in off.">
            <select className={`${inputClass} max-w-full`} aria-label="Key jack port" value={keyPort} onChange={(e) => setSettings((old) => ({ ...old, keyPort: e.target.value }))}>
              <option value="">Not used, send a tone</option>
              {keyPort && !ports.includes(keyPort) ? <option value={keyPort}>{keyPort} (not found)</option> : null}
              {ports.map((name) => <option key={name} value={name}>{name}</option>)}
            </select>
            {keyPort ? (
              <select className={inputClass} aria-label="Key line" value={keyLine} onChange={(e) => setSettings((old) => ({ ...old, keyLine: e.target.value === "rts" ? "rts" : "dtr" }))}>
                <option value="dtr">DTR</option>
                <option value="rts">RTS</option>
              </select>
            ) : null}
          </Field>
          {keyPort ? null : <>
          <Field label="Sound output">
            <select className={`${inputClass} max-w-full`} aria-label="Sound output" value={output} onChange={(e) => setSettings((old) => ({ ...old, output: e.target.value }))}>
              <option value="">System default</option>
              {output && !outputs.includes(output) ? <option value={output}>{output} (not found)</option> : null}
              {outputs.map((name) => <option key={name} value={name}>{name}</option>)}
            </select>
          </Field>
          <Field label="Level" hint="Set it so the radio's ALC barely moves. An overdriven tone is wide.">
            <input type="range" aria-label="Level" min={1} max={100} defaultValue={Math.round(level * 100)} onPointerUp={(e) => { const value = e.currentTarget.valueAsNumber / 100; setSettings((old) => ({ ...old, level: value })) }} onKeyUp={(e) => { const value = e.currentTarget.valueAsNumber / 100; setSettings((old) => ({ ...old, level: value })) }} />
            <span className="font-mono">{Math.round(level * 100)}%</span>
          </Field>
          <Field label="Tone" hint="In USB, your signal is this far above the radio's frequency.">
            <NumberInput label="Tone" value={pitchHz} min={SEND_LIMITS.pitchHz[0]} max={SEND_LIMITS.pitchHz[1]} onCommit={(value) => setSettings((old) => ({ ...old, pitchHz: value }))} /><span>Hz</span>
          </Field>
          </>}
          </>}
          <Field label="Overall speed" hint="Lower than the sending speed adds time between characters.">
            <NumberInput label="Overall speed" value={overallWpm} min={SEND_LIMITS.overallWpm[0]} max={charWpm} onCommit={(value) => setSpeed({ overallWpm: value })} /><span>WPM</span>
          </Field>
          {onPage ? null : <>
          <Field label="Wait before the first character"><NumberInput label="Wait before the first character" value={leadMs} min={SEND_LIMITS.leadMs[0]} max={SEND_LIMITS.leadMs[1]} onCommit={(value) => setSettings((old) => ({ ...old, leadMs: value }))} /><span>ms</span></Field>
          <Field label="Wait before stopping" hint="Raise it if endings are cut."><NumberInput label="Wait before stopping" value={tailMs} min={SEND_LIMITS.tailMs[0]} max={SEND_LIMITS.tailMs[1]} onCommit={(value) => setSettings((old) => ({ ...old, tailMs: value }))} /><span>ms</span></Field>
          <Field label="Longest message" hint="Longer ones are not transmitted."><NumberInput label="Longest message" value={maxKeyS} min={SEND_LIMITS.maxKeyS[0]} max={SEND_LIMITS.maxKeyS[1]} onCommit={(value) => setSettings((old) => ({ ...old, maxKeyS: value }))} /><span>s</span></Field>
          </>}
          {memories.map((memory, i) => (
            <Field key={i} label={`F${i + 1}`} hint={i === memories.length - 1 ? "{CALL} is the station you selected, {MYCALL} your call. Prosigns are written like <SK>." : undefined}>
              <input className={`${inputClass} w-full font-mono`} aria-label={`F${i + 1} text`} maxLength={200} spellCheck={false} value={memory} onChange={(e) => { const value = e.target.value; setSettings((old) => ({ ...old, memories: old.memories.map((m, n) => (n === i ? value : m)) })) }} />
            </Field>
          ))}
        </div>
      ) : null}
    </section>
  )
}
