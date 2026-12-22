import { Button } from "@fathom/ui"
import { X } from "lucide-react"
import { useCallback, useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react"
import { startDecoder } from "../decoder"
import {
  PracticePaddles, practice_characters, practice_keying, practice_lesson, practice_samples, practice_score, practice_wav,
} from "../pkg/fathom_wasm.js"
import {
  addLesson, keyFor, LAST_LEVEL, LIMITS, PRACTICE_KEY, PracticeKeyer, readPractice, weakest,
  type KeyKind, type LessonKind, type LessonScore, type Practice as Saved,
} from "../practice"
import { Field, inputClass } from "./Drawer"
import { NumberInput } from "./NumberInput"
import { useDialogFocus } from "./use-dialog-focus"

const KINDS: [LessonKind, string, string][] = [
  ["groups", "Course: random groups", "Groups"],
  ["words", "Course: words", "Words"],
  ["calls", "Made-up callsigns", "Calls"],
  ["exchanges", "Contest exchanges", "Exchanges"],
  ["message", "A numbered message", "Words in it"],
  ["own", "Your own text", ""],
]
const AUDIO_RATE = 8000
const text = (err: unknown) => (err instanceof Error ? err.message : String(err))
/** Rounded down, so 90% on screen is never short of the target. */
const percent = (share: number) => `${Math.floor(share * 100 + 1e-4)}%`

function load(): Saved {
  try {
    return readPractice(localStorage.getItem(PRACTICE_KEY))
  } catch {
    return readPractice(null)
  }
}

/** Learn to copy and send Morse. It works alone: no radio, no network, and nothing goes to the spots or a log. */
export function Practice({ live, listener, onClose }: { live: boolean; listener: boolean; onClose: () => void }) {
  const dialogRef = useRef<HTMLElement>(null)
  const [saved, setSaved] = useState(load)
  const [tab, setTab] = useState<"copy" | "send">("copy")
  const [ready, setReady] = useState(false)
  const [error, setError] = useState("")
  useDialogFocus(true, dialogRef)

  useEffect(() => {
    let gone = false
    startDecoder().then(() => { if (!gone) setReady(true) }, (err: unknown) => { if (!gone) setError(text(err)) })
    return () => { gone = true }
  }, [])
  useEffect(() => {
    try {
      localStorage.setItem(PRACTICE_KEY, JSON.stringify(saved))
    } catch {
      // Storage refused: progress lasts until the page closes.
    }
  }, [saved])
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return
      event.stopPropagation()
      onClose()
    }
    window.addEventListener("keydown", onKey, true)
    return () => window.removeEventListener("keydown", onKey, true)
  }, [onClose])

  const change = useCallback((part: Partial<Saved>) => setSaved((old) => {
    const next = { ...old, ...part }
    return { ...next, overallWpm: Math.min(next.overallWpm, next.charWpm) }
  }), [])

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/50 p-2 sm:p-4">
      <section ref={dialogRef} role="dialog" aria-modal="true" tabIndex={-1} aria-label="Morse practice"
        className="flex max-h-full w-full max-w-3xl flex-col gap-3 overflow-auto rounded-lg border border-line bg-abyss p-4 text-sm shadow-2xl">
        <div className="flex items-center gap-2">
          <h2 className="mr-3 font-semibold">Morse practice</h2>
          <Button size="sm" variant={tab === "copy" ? "default" : "outline"} aria-pressed={tab === "copy"} onClick={() => setTab("copy")}>Copy</Button>
          <Button size="sm" variant={tab === "send" ? "default" : "outline"} aria-pressed={tab === "send"} onClick={() => setTab("send")}>Send</Button>
          <button type="button" className="ml-auto rounded-md p-1 text-muted hover:text-ink" aria-label="Close practice" onClick={onClose}><X size={18} /></button>
        </div>
        <p className="text-xs text-muted">Practice never keys a radio and never adds a spot or a log entry.</p>
        {listener ? <p className="text-amber">Use headphones. If the listener's input can hear this computer's speaker, it would copy your practice as a signal.</p> : null}
        {error ? <p role="alert" className="text-amber">{error}</p> : null}
        {live ? (
          <p role="alert">Stop Live first. Otherwise the decoder could hear the practice sound and spot it.</p>
        ) : !ready ? (
          <p className="text-muted">Getting ready.</p>
        ) : tab === "copy" ? (
          <CopyPractice saved={saved} change={change} setSaved={setSaved} setError={setError} />
        ) : (
          <SendPractice saved={saved} change={change} setError={setError} />
        )}
      </section>
    </div>
  )
}

/** New text for a lesson of the chosen kind. */
function makeText(saved: Saved, own: string) {
  if (saved.kind === "own") return own.trim()
  const seed = crypto.getRandomValues(new Uint32Array(1))[0]
  return practice_lesson(saved.kind, saved.level, saved.count, seed)
}

function LessonFields({ saved, change, own, setOwn }: { saved: Saved; change: (part: Partial<Saved>) => void; own: string; setOwn: (text: string) => void }) {
  const kind = KINDS.find(([id]) => id === saved.kind)!
  return (
    <>
      <Field label="Lesson">
        <select className={`${inputClass} max-w-full`} aria-label="Lesson" value={saved.kind} onChange={(e) => change({ kind: e.target.value as LessonKind })}>
          {KINDS.map(([id, name]) => <option key={id} value={id}>{name}</option>)}
        </select>
        {saved.kind !== "own" ? (
          <span className="flex items-center gap-2">{kind[2]}
            <NumberInput label={kind[2]} value={saved.count} min={LIMITS.count[0]} max={LIMITS.count[1]} className="w-16" onCommit={(count) => change({ count })} />
          </span>
        ) : null}
      </Field>
      {saved.kind === "own" ? (
        <textarea className={`${inputClass} h-20 w-full py-1 font-mono`} aria-label="Your own text" placeholder="Text to send. Write prosigns like <SK>." maxLength={4000} value={own} onChange={(e) => setOwn(e.target.value)} />
      ) : null}
      {saved.kind === "groups" || saved.kind === "words" ? (
        <Field label="Characters" hint={practice_characters(saved.level).split("").join(" ")}>
          <NumberInput label="Course characters" value={saved.level} min={LIMITS.level[0]} max={LIMITS.level[1]} className="w-16" onCommit={(level) => change({ level })} />
          <span className="text-muted">of {LAST_LEVEL}. Copy 90% of a lesson to add the next.</span>
        </Field>
      ) : null}
    </>
  )
}

function CopyPractice({ saved, change, setSaved, setError }: {
  saved: Saved
  change: (part: Partial<Saved>) => void
  setSaved: (next: (old: Saved) => Saved) => void
  setError: (message: string) => void
}) {
  const [own, setOwn] = useState("")
  const [answer, setAnswer] = useState("")
  const [written, setWritten] = useState("")
  const [score, setScore] = useState<{ result: LessonScore; added: string } | null>(null)
  const [playing, setPlaying] = useState(false)
  const audio = useRef<AudioContext | null>(null)
  const copyRef = useRef<HTMLTextAreaElement>(null)

  const stop = useCallback(() => {
    void audio.current?.close()
    audio.current = null
    setPlaying(false)
  }, [])
  useEffect(() => () => { void audio.current?.close() }, [])

  const play = (lesson: string) => {
    stop()
    setError("")
    try {
      const samples = practice_samples(lesson, saved.charWpm, saved.overallWpm, saved.pitchHz)
      const context = new AudioContext()
      audio.current = context
      const buffer = context.createBuffer(1, samples.length, AUDIO_RATE)
      buffer.copyToChannel(new Float32Array(samples), 0)
      const source = context.createBufferSource()
      source.buffer = buffer
      source.connect(context.destination)
      source.onended = () => { if (audio.current === context) stop() }
      source.start(context.currentTime + 0.2)
      void context.resume()
      setPlaying(true)
      copyRef.current?.focus()
      return true
    } catch (err) {
      setError(text(err))
      return false
    }
  }
  const begin = () => {
    try {
      const lesson = makeText(saved, own)
      if (!play(lesson)) return
      setAnswer(lesson)
      setWritten("")
      setScore(null)
    } catch (err) {
      setError(text(err))
    }
  }
  const check = () => {
    stop()
    try {
      const result = JSON.parse(practice_score(answer, written, saved.level)) as LessonScore
      // The learner's own text is not part of the course.
      if (saved.kind === "own") setScore({ result, added: "" })
      else {
        setScore({ result, added: result.level > saved.level ? practice_characters(result.level).slice(-1) : "" })
        setSaved((old) => addLesson(old, result))
      }
    } catch (err) {
      setError(text(err))
    }
  }
  const save = () => {
    try {
      const url = URL.createObjectURL(new Blob([new Uint8Array(practice_wav(answer, saved.charWpm, saved.overallWpm, saved.pitchHz))], { type: "audio/wav" }))
      const link = document.createElement("a")
      link.href = url
      link.download = "morse-practice.wav"
      link.click()
      window.setTimeout(() => URL.revokeObjectURL(url), 60_000)
    } catch (err) {
      setError(text(err))
    }
  }
  const open = answer !== "" && !score
  return (
    <>
      <fieldset disabled={open} className="min-w-0">
        <LessonFields saved={saved} change={change} own={own} setOwn={setOwn} />
      </fieldset>
      <Field label="Speed" hint="A lower overall speed adds time between characters, not inside them.">
        <NumberInput label="Character speed" value={saved.charWpm} min={LIMITS.charWpm[0]} max={LIMITS.charWpm[1]} className="w-16" onCommit={(charWpm) => change({ charWpm })} />
        <span>WPM characters</span>
        <NumberInput label="Overall speed" value={saved.overallWpm} min={LIMITS.overallWpm[0]} max={saved.charWpm} className="w-16" onCommit={(overallWpm) => change({ overallWpm })} />
        <span>WPM overall</span>
      </Field>
      <Field label="Pitch">
        <NumberInput label="Pitch" value={saved.pitchHz} min={LIMITS.pitchHz[0]} max={LIMITS.pitchHz[1]} className="w-20" onCommit={(pitchHz) => change({ pitchHz })} />
        <span>Hz</span>
      </Field>
      <div className="flex flex-wrap gap-2">
        {playing ? <Button size="sm" onClick={stop}>Stop</Button> : open ? <Button size="sm" onClick={() => play(answer)}>Play again</Button> : null}
        {!playing ? <Button size="sm" variant={open ? "outline" : "default"} disabled={saved.kind === "own" && own.trim() === ""} onClick={begin}>New lesson</Button> : null}
        {answer ? <Button size="sm" variant="outline" onClick={save}>Save as WAV</Button> : null}
      </div>
      {answer ? (
        <>
          <textarea ref={copyRef} className={`${inputClass} h-28 w-full py-1 font-mono text-base uppercase`} aria-label="What you hear" placeholder="Type what you hear"
            autoCapitalize="characters" autoComplete="off" autoCorrect="off" spellCheck={false} maxLength={8000} readOnly={score !== null} value={written} onChange={(e) => setWritten(e.target.value)} />
          {!score ? <div><Button size="sm" variant="outline" disabled={written.trim() === ""} onClick={check}>Check my copy</Button></div> : null}
        </>
      ) : null}
      {score ? <Result score={score.result} answer={answer} added={score.added} /> : null}
      {saved.lessons > 0 ? <Progress saved={saved} /> : null}
    </>
  )
}

function Result({ score, answer, added }: { score: LessonScore; answer: string; added: string }) {
  const weak = weakest(score.characters)
  return (
    <section aria-label="Result" role="status" className="rounded-md border border-line p-3">
      <p className="font-medium">{percent(score.accuracy)}: {score.copied} of {score.sent} right, {score.missed} missed, {score.extra} extra</p>
      {added ? <p>Well copied. The next lesson adds <span className="font-mono">{added}</span>.</p> : null}
      {weak.length > 0 ? <p>Weakest: <span className="font-mono">{weak.map(([name, share]) => `${name} ${percent(share)}`).join(", ")}</span></p> : null}
      {score.confused.length > 0 ? <p>Mixed up: <span className="font-mono">{score.confused.slice(0, 8).map(([sent, wrote, times]) => `${sent} as ${wrote}${times > 1 ? ` ×${times}` : ""}`).join(", ")}</span></p> : null}
      <p className="mt-1 break-words">Sent: <span className="font-mono">{answer}</span></p>
    </section>
  )
}

function Progress({ saved }: { saved: Saved }) {
  const weak = weakest(saved.totals)
  return (
    <p className="text-xs text-muted">
      {saved.lessons} {saved.lessons === 1 ? "lesson" : "lessons"} so far.{weak.length > 0 ? ` Weakest overall: ${weak.map(([name, share]) => `${name} ${percent(share)}`).join(", ")}.` : ""}
    </p>
  )
}

type Keyed = { text: string; wpm: number; dahRatio: number | null; unevenness: number }

function SendPractice({ saved, change, setError }: { saved: Saved; change: (part: Partial<Saved>) => void; setError: (message: string) => void }) {
  const [own, setOwn] = useState("")
  const [target, setTarget] = useState("")
  const [keyed, setKeyed] = useState<Keyed | null>(null)
  const [score, setScore] = useState<LessonScore | null>(null)
  const keyer = useRef<PracticeKeyer | null>(null)
  const { key, keyWpm, pitchHz, swap } = saved

  const drop = useCallback(() => {
    keyer.current?.close()
    keyer.current = null
  }, [])
  /** Made on the first press, because browsers allow sound only then. */
  const press = useCallback((which: "dit" | "dah" | "key", down: boolean, at: number) => {
    if (!keyer.current) {
      if (!down) return
      const made: PracticeKeyer = new PracticeKeyer(pitchHz, key === "straight" ? null : new PracticePaddles(keyWpm, key === "b"), () => {
        const copy = practice_keying(new Float64Array(made.edges), keyWpm)
        setKeyed(copy ? (JSON.parse(copy) as Keyed) : null)
      })
      keyer.current = made
    }
    keyer.current.press(which, down, at)
  }, [key, keyWpm, pitchHz])
  // A new speed, pitch or key starts afresh.
  useEffect(() => drop, [press, drop])

  const clear = () => {
    drop()
    setKeyed(null)
    setScore(null)
  }
  const settings = (part: Partial<Saved>) => {
    clear()
    change(part)
  }

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const tag = (event.target as HTMLElement | null)?.tagName
      if (tag === "INPUT" || tag === "SELECT" || tag === "TEXTAREA") return
      const which = keyFor(event.code, key, swap)
      if (!which) return
      event.preventDefault()
      event.stopPropagation()
      if (!event.repeat) press(which, event.type === "keydown", event.timeStamp)
    }
    const letGo = () => keyer.current?.release()
    window.addEventListener("keydown", onKey, true)
    window.addEventListener("keyup", onKey, true)
    window.addEventListener("blur", letGo)
    return () => {
      window.removeEventListener("keydown", onKey, true)
      window.removeEventListener("keyup", onKey, true)
      window.removeEventListener("blur", letGo)
      letGo()
    }
  }, [press, key, swap])

  const begin = () => {
    setError("")
    clear()
    try {
      setTarget(makeText(saved, own))
    } catch (err) {
      setError(text(err))
    }
  }
  const check = () => {
    keyer.current?.release()
    try {
      setScore(JSON.parse(practice_score(target, keyed?.text ?? "", saved.level)) as LessonScore)
    } catch (err) {
      setError(text(err))
    }
  }
  const pad = (which: "dit" | "dah" | "key", label: string) => (
    <button key={which} type="button" className="h-24 min-w-28 flex-1 touch-none select-none rounded-md border border-line bg-panel text-base active:bg-amber active:text-abyss"
      onPointerDown={(e: ReactPointerEvent<HTMLButtonElement>) => {
        if (e.button !== 0) return
        // The release counts even when the pointer slides off.
        e.currentTarget.setPointerCapture(e.pointerId)
        press(which, true, e.timeStamp)
      }}
      onPointerUp={(e) => press(which, false, e.timeStamp)}
      onPointerCancel={(e) => press(which, false, e.timeStamp)}
      onContextMenu={(e) => e.preventDefault()}>
      {label}
    </button>
  )
  const paddles = [pad("dit", "Dit"), pad("dah", "Dah")]
  return (
    <>
      <LessonFields saved={saved} change={change} own={own} setOwn={setOwn} />
      <div><Button size="sm" disabled={saved.kind === "own" && own.trim() === ""} onClick={begin}>New text to send</Button></div>
      {target ? <p className="break-words rounded-md border border-line p-3 font-mono text-base" aria-label="Text to send">{target}</p> : null}
      <Field label="Key" hint={key === "straight" ? "Hold the button, Space or either Ctrl key." : "Hold the buttons, both Ctrl keys, or [ and ]. A USB paddle adapter that sends Ctrl works too."}>
        <select className={inputClass} aria-label="Key" value={key} onChange={(e) => settings({ key: e.target.value as KeyKind })}>
          <option value="straight">Straight key</option>
          <option value="a">Paddles, iambic A</option>
          <option value="b">Paddles, iambic B</option>
        </select>
        <NumberInput label="Sending speed" value={keyWpm} min={LIMITS.keyWpm[0]} max={LIMITS.keyWpm[1]} className="w-16" onCommit={(wpm) => settings({ keyWpm: wpm })} />
        <span>WPM</span>
        {key !== "straight" ? <label className="flex items-center gap-1"><input type="checkbox" checked={swap} onChange={(e) => settings({ swap: e.target.checked })} /> Swap paddles</label> : null}
      </Field>
      <div className="flex gap-2">{key === "straight" ? pad("key", "Key") : swap ? paddles.reverse() : paddles}</div>
      <p className="min-h-6 break-words" role="log" aria-label="What you sent">You sent: <span className="font-mono">{keyed?.text ?? ""}</span></p>
      {keyed ? (
        <p className="text-muted">
          {keyed.wpm.toFixed(0)} WPM{keyed.dahRatio !== null ? `, a dah is ${keyed.dahRatio.toFixed(1)} dits (3 is ideal)` : ""}{key === "straight" ? `, lengths off by ${percent(keyed.unevenness)} of a dit` : ""}. A * is a pattern that is no character.
        </p>
      ) : null}
      <div className="flex gap-2">
        <Button size="sm" variant="outline" disabled={!target || !keyed} onClick={check}>Check my sending</Button>
        <Button size="sm" variant="outline" disabled={!keyed} onClick={clear}>Clear</Button>
      </div>
      {score ? <Result score={score} answer={target} added="" /> : null}
    </>
  )
}
