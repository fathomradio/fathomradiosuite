import { talkKeyProblem } from "./talk.ts"
import { Button, cn, RecordingList } from "@fathom/ui"
import { useCallback, useEffect, useState } from "react"

import type { Backend } from "./api.ts"
import type { VoiceSender } from "./bus.ts"
import { clipLine, type Clip, editOf, heardIn, type Level, levelWords, meter, operatorKey, PLAIN_PROFILE, readSenderCards, saveSenderCards, senderCommand, type SenderView, senderWords, tapeWords, type VoiceEdit, type VoiceMessage, type VoiceProfile, type VoiceView } from "./voice.ts"

/** What the voice side is doing, read often while it is on. */
export function useVoice(backend: Backend, open: boolean): [VoiceView | null, (v: VoiceView) => void] {
  const [view, setView] = useState<VoiceView | null>(null)
  const often = open || view?.on === true
  useEffect(() => {
    let live = true
    const read = () => backend.voiceView().then((v) => live && setView(v), () => {})
    read()
    const every = often ? setInterval(read, 300) : undefined
    return () => {
      live = false
      clearInterval(every)
    }
  }, [backend, often])
  return [view, setView]
}

function Meter({ level, label }: { level: Level; label: string }) {
  const words = levelWords(level)
  return (
    <span className="flex items-center gap-2 text-xs">
      <span role="meter" aria-label={label} aria-valuemin={-60} aria-valuemax={0} aria-valuenow={Math.round(Math.max(-60, level.peakDb))} aria-valuetext={words.text} className="inline-block h-2 w-24 rounded bg-line">
        <span className={cn("block h-2 rounded", words.ok ? "bg-ink" : "bg-amber")} style={{ width: `${meter(level.peakDb) * 100}%` }} />
      </span>
      <span className={words.ok ? "text-muted" : "text-amber"}>{words.text}</span>
    </span>
  )
}

/** Listening, hearing again and keeping, beside the entry line. */
export function VoiceBar({ backend, view, onKeep, onOpen, onSaid }: { backend: Backend; view: VoiceView; onKeep: (seconds: number) => void; onOpen: () => void; onSaid: (text: string) => void }) {
  const tape = tapeWords(view)
  const play = (seconds: number) => backend.voicePlay({ kind: "last", seconds }).catch((e) => onSaid(String(e)))
  return (
    <div role="group" aria-label="Voice" className="mt-2 flex flex-wrap items-center gap-2 text-xs text-muted">
      <span>{view.listening ? "Listening" : view.radio ? "Not listening" : "Choose the radio's sound card"}</span>
      {view.listening && <Meter level={view.level} label="Receiver level" />}
      {tape && <span className={tape.ok ? "text-ink" : "text-amber"}>{tape.text}</span>}
      {view.playing ? (
        <>
          <span className="text-ink">Playing {view.playing.what}, {Math.floor(view.playing.at)} of {Math.ceil(view.playing.of)} s</span>
          <Button size="sm" variant="outline" onClick={() => backend.voiceStop()}>Stop</Button>
        </>
      ) : (
        [10, 30, 60].map((s) => <Button key={s} size="sm" variant="ghost" disabled={view.past < 1} onClick={() => play(s)}>Hear {s} s again</Button>)
      )}
      <Button size="sm" variant="ghost" disabled={view.past < 1} onClick={() => onKeep(60)}>Keep the last minute</Button>
      <Button size="sm" variant="ghost" onClick={onOpen}>Voice…</Button>
      {view.problem && <span role="alert" className="text-amber">{view.problem}</span>}
    </div>
  )
}

/** What the voice sender does, and the switch for keying by voice. */
export function SenderBar({ sender, onArm, onStop, talkKey, talk }: {
  sender: VoiceSender
  onArm: (on: boolean, byHand?: boolean) => void
  onStop: () => void
  /** The key that is held to talk, or empty. */
  talkKey: string
  talk: { hold(): void; release(): void }
}) {
  const words = senderWords(sender)
  const live = sender.sending !== "" || sender.vox === "open"
  return (
    <div role="group" aria-label="Voice sender" className="mt-2 flex flex-wrap items-center gap-2 text-xs text-muted">
      <span role="status" className={cn(live && "font-medium text-amber", !live && words && "text-ink")}>{words ?? "The voice sender is ready"}</span>
      {sender.sending !== "" && <Button size="sm" variant="outline" onClick={onStop}>Stop</Button>}
      {sender.vox !== "off"
        ? <Button size="sm" variant="outline" onClick={() => onArm(false)}>{sender.byHand ? "Switch off the talk key" : "Switch off voice keying"}</Button>
        : sender.microphone && <Button size="sm" variant="ghost" onClick={() => onArm(true)}>Start voice keying</Button>}
      {sender.vox === "off" && sender.microphone && sender.takesHand && <Button size="sm" variant="ghost" onClick={() => onArm(true, true)}>Turn on the talk key</Button>}
      {sender.vox !== "off" && sender.byHand && (
        <Button
          size="sm" className="touch-none select-none" aria-pressed={sender.vox === "open"}
          onPointerDown={(e) => {
            if (e.button !== 0) return
            e.currentTarget.setPointerCapture(e.pointerId)
            talk.hold()
          }}
          onPointerUp={talk.release} onPointerCancel={talk.release} onLostPointerCapture={talk.release}
          onContextMenu={(e) => e.preventDefault()}
        >Hold to talk{talkKey && ` (${talkKey})`}</Button>
      )}
      {sender.problem && <span role="alert" className="text-amber">{sender.problem}</span>}
    </div>
  )
}

/** Recordings, each to hear, write down, hold or delete. */
export function ClipList({ backend, clips, reader, onClips, onUse }: { backend: Backend; clips: Clip[]; reader: boolean; onClips: (all: Clip[]) => void; onUse?: (call: string) => void }) {
  const [busy, setBusy] = useState("")
  const [problem, setProblem] = useState("")
  const fail = (e: unknown) => setProblem(String(e))
  const change = (id: string, keep: boolean | null) => backend.changeClip(id, keep).then(onClips, fail)
  return (
    <>
      <ul aria-label="Recordings" className="flex max-h-60 flex-col gap-1 overflow-auto text-xs">
        {clips.map((c) => {
          const heard = c.text ? heardIn(c.text) : null
          return (
            <li key={c.id} className="rounded border border-line p-2">
              <div className="flex flex-wrap items-center gap-1">
                <span className="mr-auto font-mono">{clipLine(c)}</span>
                <Button size="sm" type="button" variant="ghost" onClick={() => {
                  setProblem("")
                  backend.voicePlay({ kind: "clip", id: c.id }).catch(fail)
                }}>Hear</Button>
                {reader && <Button size="sm" type="button" variant="ghost" disabled={busy !== ""} onClick={() => {
                  setBusy(c.id)
                  setProblem("")
                  backend.readOutClip(c.id).then(() => backend.voiceClips()).then(onClips, fail).finally(() => setBusy(""))
                }}>{busy === c.id ? "Writing…" : "Write down"}</Button>}
                <label className="flex items-center gap-1"><input type="checkbox" checked={c.keep} onChange={(e) => change(c.id, e.target.checked)} />Hold</label>
                <Button size="sm" type="button" variant="ghost" aria-label={`Delete ${clipLine(c)}`} onClick={() => change(c.id, null)}>Delete</Button>
              </div>
              {c.text && <p className="mt-1">“{c.text}” <span className="text-muted">Written by a program. It can be wrong.</span></p>}
              {heard && (heard.calls.length > 0 || heard.report || heard.numbers.length > 0) && (
                <p className="mt-1 flex flex-wrap items-center gap-1">Perhaps
                  {heard.calls.map((call) => onUse
                    ? <Button key={call} size="sm" type="button" variant="outline" onClick={() => onUse(call)}>Use {call}</Button>
                    : <span key={call} className="font-mono">{call}</span>)}
                  {heard.report && <span className="font-mono">report {heard.report}</span>}
                  {heard.numbers.map((n) => <span key={n} className="font-mono">{n}</span>)}
                </p>
              )}
            </li>
          )
        })}
      </ul>
      {problem && <p role="alert" className="text-xs text-amber">{problem}</p>}
    </>
  )
}

/** The recordings of one contact. Nothing shows when there are none. */
export function ContactClips({ backend, of }: { backend: Backend; of: (all: Clip[]) => Clip[] }) {
  const [all, setAll] = useState<Clip[]>([])
  const [reader, setReader] = useState(false)
  useEffect(() => {
    backend.voiceClips().then(setAll, () => {})
    backend.voiceView().then((v) => setReader(v.reader !== null), () => {})
  }, [backend])
  const mine = of(all)
  if (!mine.length) return null
  return (
    <section aria-label="Recordings of this contact">
      <h3 className="mb-1 text-sm font-medium">Recordings</h3>
      <ClipList backend={backend} clips={mine} reader={reader} onClips={setAll} />
    </section>
  )
}

/** Everything about sound: the cards, the recordings, and the operator's own microphone and messages. */
export function VoicePanel({ backend, view, field, operator, names, talkKey, onTalkKey, onView, onUse }: {
  backend: Backend
  view: VoiceView
  field: string
  /** Whose microphone and messages. Empty without a station profile. */
  operator: string
  /** The names the function keys use. */
  names: string[]
  /** The key that is held to talk, or empty. */
  talkKey: string
  onTalkKey: (code: string) => void
  onView: (v: VoiceView) => void
  onUse: (call: string) => void
}) {
  const [cards, setCards] = useState<{ inputs: string[]; outputs: string[] }>({ inputs: [], outputs: [] })
  const [clips, setClips] = useState<Clip[]>([])
  const [suite, setSuite] = useState(false)
  const [problem, setProblem] = useState("")
  const fail = useCallback((e: unknown) => setProblem(String(e)), [])
  const find = useCallback(() => backend.voiceDevices().then(setCards, fail), [backend, fail])
  useEffect(() => {
    find()
  }, [find])
  useEffect(() => {
    backend.voiceClips().then(setClips, fail)
  }, [backend, view.clips, fail])
  const tape = tapeWords(view)
  const set = (part: Partial<VoiceEdit>) => {
    setProblem("")
    backend.setVoice({ ...editOf(view), ...part }).then(onView, fail)
  }
  const card = (label: string, value: string, all: string[], onChange: (name: string) => void) => (
    <label className="flex flex-col gap-1 text-xs text-muted">{label}
      <select className={`${field} max-w-72 font-sans`} value={value} onChange={(e) => onChange(e.target.value)}>
        <option value="">Choose…</option>
        {[...new Set([...(value ? [value] : []), ...all])].map((n) => <option key={n} value={n}>{n}{all.includes(n) ? "" : " (not here)"}</option>)}
      </select>
    </label>
  )
  return (
    <div className="flex flex-col gap-4 text-sm">
      <section aria-label="Listening" className="flex flex-col gap-2">
        <label className="flex items-center gap-2 font-medium">
          <input type="checkbox" role="switch" aria-checked={view.on} checked={view.on} onChange={(e) => set({ on: e.target.checked })} />Listen to the radio
        </label>
        <p className="text-xs text-muted">The last minutes stay in memory so you can hear them again. Nothing is saved until you keep it or record a contest, and listening never keys the radio.</p>
        <div className="flex flex-wrap items-end gap-3">
          {card("The radio's sound card", view.radio, cards.inputs.filter((n) => n !== view.second), (radio) => set({ radio }))}
          {card("Your speaker", view.speaker, cards.outputs.filter((n) => n !== view.radio && n !== view.second), (speaker) => set({ speaker }))}
          <Button size="sm" variant="ghost" onClick={find}>Refresh audio devices</Button>
        </div>
        <p className="text-xs text-muted">Your speaker must not be a card that feeds the radio: a radio with VOX would send what you play. The radio's own card is left out.</p>
        {view.on && view.radio && <Meter level={view.level} label="Receiver level" />}
        <div className="flex flex-wrap items-center gap-4 text-xs">
          <label className="flex items-center gap-2"><input type="checkbox" checked={view.monitor} onChange={(e) => set({ monitor: e.target.checked })} />Play the radio on my speaker</label>
          <label className="flex items-center gap-2">Remember
            <select className={`${field} font-sans`} value={view.minutes} onChange={(e) => set({ minutes: Number(e.target.value) })}>
              {[1, 2, 5, 10].map((m) => <option key={m} value={m}>{m} min</option>)}
            </select>
          </label>
        </div>
        <details open={view.second !== ""}>
          <summary className="cursor-pointer text-xs">A second radio on the other ear</summary>
          <div className="mt-2 flex flex-wrap items-end gap-3">
            {card("The second radio's sound card", view.second, cards.inputs.filter((n) => n !== view.radio), (second) => set({ second }))}
            <label className="flex flex-col gap-1 text-xs text-muted">Heard
              <select className={`${field} font-sans`} value={view.ears} onChange={(e) => set({ ears: e.target.value as VoiceEdit["ears"] })}>
                <option value="own">First radio left, second right</option>
                <option value="typed">The radio I type for, on both ears</option>
              </select>
            </label>
          </div>
          <p className="mt-1 text-xs text-muted">{!view.monitor && "Switch on “Play the radio on my speaker” to hear them. "}While one radio sends a message, both ears hear the other. The second radio is only played: the last minutes, recordings and the contest recording are of the first.</p>
        </details>
      </section>
      <section aria-label="Contest recording" className="flex flex-col gap-2">
        <h3 className="font-medium">Contest recording</h3>
        <label className="flex items-center gap-2 text-xs">
          <input
            type="checkbox" role="switch" aria-checked={view.tapeSince !== null} checked={view.tapeSince !== null} disabled={!view.on || !view.radio}
            onChange={(e) => {
              setProblem("")
              backend.setVoiceTape(e.target.checked).then(onView, fail)
            }}
          />Record everything without a break
        </label>
        {tape && <p role="status" className={cn("text-xs", !tape.ok && "text-amber")}>{tape.text}</p>}
        <p className="text-xs text-muted">CQ World Wide asks for one from single operators who compete for a top five place. It needs what you sent as well, so switch on the monitor or sidetone in the radio’s sound output and listen to a minute of it first. Both ears are on one channel. Each hour is a WAV file of 58 MB in <span className="break-all font-mono">{view.tape.folder}</span>. It goes on after a restart, ends after 60 hours, and is never deleted for you.</p>
      </section>
      <section aria-label="Kept recordings" className="flex flex-col gap-2">
        <h3 className="font-medium">Recordings</h3>
        <div className="flex flex-wrap items-center gap-4 text-xs">
          <label className="flex items-center gap-2"><input type="checkbox" checked={view.withContacts} onChange={(e) => set({ withContacts: e.target.checked })} />Keep the sound of each phone contact I log</label>
          <label className="flex items-center gap-2">Delete after
            <select className={`${field} font-sans`} value={view.keepDays} onChange={(e) => set({ keepDays: Number(e.target.value) })}>
              {[...new Set([7, 30, 90, 365, view.keepDays || 30])].sort((a, b) => a - b).map((d) => <option key={d} value={d}>{d} days</option>)}
              <option value={0}>never</option>
            </select>
          </label>
        </div>
        <p className="text-xs text-muted">They stay in <span className="break-all font-mono">{view.folder}</span>. No backup, shared log or upload includes them. In some places you must tell the other station that you record.</p>
        {clips.length ? <ClipList backend={backend} clips={clips} reader={view.reader !== null} onClips={setClips} onUse={onUse} /> : <p className="text-xs text-muted">None kept.</p>}
        <div className="flex flex-wrap items-center gap-2 text-xs text-muted">
          <span className="break-all">Written down by: {view.reader ? <span className="font-mono">{view.reader}</span> : "no program"}{view.model && <> with <span className="font-mono">{view.model}</span></>}</span>
          <Button size="sm" variant="ghost" onClick={() => backend.chooseVoiceReader(false).then(onView, fail)}>Program…</Button>
          {view.reader && <Button size="sm" variant="ghost" onClick={() => backend.chooseVoiceReader(true).then(onView, fail)}>Speech model…</Button>}
          {view.reader && <Button size="sm" variant="ghost" onClick={() => backend.forgetVoiceReader().then(onView, fail)}>Remove</Button>}
        </div>
        <p className="text-xs text-muted">Choose whisper.cpp's program and a model for it, or a program of your own that gets the file's name and prints the words. It runs only when you press Write down.</p>
      </section>
      <details onToggle={(e) => setSuite(e.currentTarget.open)}>
        <summary className="cursor-pointer font-medium">Recordings of all Fathom apps</summary>
        {suite && <div className="mt-2"><RecordingList read={backend.recordings} forget={backend.forgetRecording} open={{ name: "Show the file", can: () => true, go: (r) => void backend.showRecording(r.id).catch(fail) }} /></div>}
      </details>
      {operator
        ? <OwnVoice key={operator} backend={backend} view={view} field={field} operator={operator} names={names} mics={cards.inputs.filter((n) => n !== view.radio)} onView={onView} />
        : <p className="text-xs text-muted">Set the station call in Settings to record messages.</p>}
      <Sender backend={backend} view={view} field={field} mic={view.profiles[operatorKey(operator)]?.mic ?? ""} outputs={cards.outputs.filter((n) => n !== view.speaker)} />
      <TalkKey code={talkKey} onCode={onTalkKey} />
      {(problem || view.problem) && <p role="alert" className="text-xs text-amber">{problem || view.problem}</p>}
    </div>
  )
}

/** Choose the key that is held to talk. */
function TalkKey({ code, onCode }: { code: string; onCode: (code: string) => void }) {
  const [asking, setAsking] = useState(false)
  const [why, setWhy] = useState("")
  return (
    <section aria-label="Talk key" className="flex flex-col gap-1 text-xs">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-sm font-medium">Talk key</span>
        <span className="font-mono">{code || "none"}</span>
        <Button
          size="sm" variant="outline" aria-pressed={asking} onClick={() => {
            setWhy("")
            setAsking(!asking)
          }}
          onBlur={() => setAsking(false)}
          onKeyDown={(e) => {
            if (!asking || e.key === "Tab") return
            e.preventDefault()
            e.stopPropagation()
            setAsking(false)
            if (e.key === "Escape") return
            const problem = talkKeyProblem(e)
            setWhy(problem ?? "")
            if (!problem) onCode(e.code)
          }}
        >{asking ? "Press the key or pedal…" : "Choose…"}</Button>
        {code && <Button size="sm" variant="ghost" onClick={() => onCode("")}>None</Button>}
      </div>
      {why && <p role="alert" className="text-amber">{why}.</p>}
      <p className="text-muted">Hold it to talk while the talk key is on. A foot pedal or a Stream Deck that types a key works the same way, for this and for F1 to F8. This window must be in front.</p>
    </section>
  )
}

function OwnVoice({ backend, view, field, operator, names, mics, onView }: { backend: Backend; view: VoiceView; field: string; operator: string; names: string[]; mics: string[]; onView: (v: VoiceView) => void }) {
  const profile = view.profiles[operatorKey(operator)] ?? PLAIN_PROFILE
  const [messages, setMessages] = useState<VoiceMessage[]>([])
  const [name, setName] = useState(names[0] ?? "cq")
  const [problem, setProblem] = useState("")
  const fail = useCallback((e: unknown) => setProblem(String(e)), [])
  useEffect(() => {
    backend.voiceMessages(operator).then(setMessages, fail)
  }, [backend, operator, fail])
  const set = (part: Partial<VoiceProfile>) => backend.setVoiceProfile(operator, { ...profile, ...part }).then(onView, fail)
  const act = (job: Promise<unknown>) => {
    setProblem("")
    job.catch(fail)
  }
  const slide = (label: string, key: "gainDb" | "lowCutHz" | "highCutHz" | "presenceDb" | "voxDb" | "hangMs", min: number, max: number, step: number, unit: string) => (
    <label className="flex flex-col gap-1 text-xs text-muted">{label}: {profile[key]} {unit}
      <input type="range" min={min} max={max} step={step} value={profile[key]} onChange={(e) => set({ [key]: Number(e.target.value) })} />
    </label>
  )
  return (
    <section aria-label="Microphone and messages" className="flex flex-col gap-2">
      <h3 className="font-medium">Microphone and messages of {operator}</h3>
      <div className="flex flex-wrap items-end gap-3">
        <label className="flex flex-col gap-1 text-xs text-muted">Microphone
          <select className={`${field} max-w-72 font-sans`} value={profile.mic} onChange={(e) => set({ mic: e.target.value })}>
            <option value="">Choose…</option>
            {[...new Set([...(profile.mic ? [profile.mic] : []), ...mics])].map((n) => <option key={n} value={n}>{n}</option>)}
          </select>
        </label>
        {slide("Gain", "gainDb", -20, 20, 1, "dB")}
        {slide("Cut below", "lowCutHz", 0, 400, 25, "Hz")}
        {slide("Cut above", "highCutHz", 2000, 6000, 100, "Hz")}
        {slide("Clearness", "presenceDb", -12, 12, 1, "dB")}
        {slide("Voice keying above", "voxDb", -60, -3, 1, "dB")}
        {slide("Hold after a word", "hangMs", 100, 3000, 100, "ms")}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        {view.recording === null
          ? <Button size="sm" variant="outline" disabled={!view.on || !profile.mic} onClick={() => act(backend.voiceRecord(operator))}>Record</Button>
          : <Button size="sm" variant="outline" onClick={() => act(backend.voiceStop())}>Stop, {Math.floor(view.recording)} s</Button>}
        {(view.recording !== null || view.take !== null) && <Meter level={view.micLevel} label="Microphone level" />}
        {view.take !== null && (
          <>
            <Button size="sm" variant="ghost" onClick={() => act(backend.voicePlay({ kind: "take", operator }))}>Play recording</Button>
            <label className="flex items-center gap-2 text-xs text-muted">Save as
              <select className={`${field} font-sans`} value={name} onChange={(e) => setName(e.target.value)}>{names.map((n) => <option key={n} value={n}>{n}{messages.some((m) => m.name === n) ? " (recorded)" : ""}</option>)}</select>
            </label>
            <Button size="sm" onClick={() => act(backend.voiceMessage(operator, name, true).then((all) => {
              setMessages(all)
              // On to the next one that is missing.
              const missing = names.filter((n) => !all.some((m) => m.name === n))
              setName(missing.find((n) => names.indexOf(n) > names.indexOf(name)) ?? missing[0] ?? name)
            }))}>Save</Button>
          </>
        )}
      </div>
      <p className="text-xs text-muted">Recording also checks the microphone. The quiet around a message is cut off, and the settings above go into it as it is saved. The names are those of the phone function keys in Settings. A key with a serial number or a call also needs n0 to n9, a to z and slash, each said by itself. A recording named after a whole exchange, such as ma, is used in place of its letters.</p>
      {messages.length > 0 && (
        <ul aria-label="Messages" className="flex flex-wrap gap-2 text-xs">
          {messages.map((m) => (
            <li key={m.name} className="flex items-center gap-1 rounded border border-line px-2 py-1"><span className="font-mono">{m.name}</span> {m.seconds.toFixed(1)} s
              <Button size="sm" variant="ghost" onClick={() => act(backend.voicePlay({ kind: "message", operator, name: m.name }))}>Hear</Button>
              <Button size="sm" variant="ghost" aria-label={`Delete ${m.name}`} onClick={() => act(backend.voiceMessage(operator, m.name, false).then(setMessages))}>Delete</Button>
            </li>
          ))}
        </ul>
      )}
      {problem && <p role="alert" className="text-xs text-amber">{problem}</p>}
    </section>
  )
}

/** Start and stop the station's program that puts the recordings and the microphone on the air. */
function Sender({ backend, view, field, mic, outputs }: { backend: Backend; view: VoiceView; field: string; mic: string; outputs: string[] }) {
  const [cards, setCards] = useState(() => readSenderCards(localStorage))
  const [now, setNow] = useState<SenderView>({ running: false, said: "" })
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState("")
  useEffect(() => {
    let live = true
    const read = () => backend.phoneSender().then((v) => live && setNow(v), () => {})
    read()
    const every = setInterval(read, 1_000)
    return () => {
      live = false
      clearInterval(every)
    }
  }, [backend])
  const choose = (part: Partial<typeof cards>) => {
    const next = { ...cards, ...part }
    setCards(next)
    saveSenderCards(localStorage, next)
  }
  const run = (job: Promise<SenderView>) => {
    setProblem("")
    setBusy(true)
    job.then(setNow, (e) => setProblem(String(e))).finally(() => setBusy(false))
  }
  const card = (label: string, key: "output" | "monitor", none: string, all: string[]) => (
    <label className="flex flex-col gap-1 text-xs text-muted">{label}
      <select className={`${field} max-w-72 font-sans`} disabled={now.running} value={cards[key]} onChange={(e) => choose({ [key]: e.target.value })}>
        <option value="">{none}</option>
        {[...new Set([...(cards[key] ? [cards[key]] : []), ...all])].map((n) => <option key={n} value={n}>{n}{all.includes(n) ? "" : " (not here)"}</option>)}
      </select>
    </label>
  )
  return (
    <section aria-label="Voice sender" className="flex flex-col gap-2">
      <h3 className="font-medium">Voice sender</h3>
      <p className="text-xs text-muted">This program of Fathom Station puts your messages, and your microphone when you key by voice, on the air. It sends only what you ask for, never starts by itself, and ends with the logger.</p>
      <div className="flex flex-wrap items-end gap-3">
        {card("Sound card that feeds the radio", "output", "Choose…", outputs.filter((n) => n !== cards.monitor))}
        {card("Hear messages on", "monitor", "Nothing", outputs.filter((n) => n !== cards.output))}
        {now.running
          ? <Button size="sm" variant="outline" disabled={busy} onClick={() => run(backend.stopPhoneSender())}>Stop voice sender</Button>
          : <Button size="sm" variant="outline" disabled={busy || !cards.output} onClick={() => run(backend.startPhoneSender({ ...cards, mic }))}>Start voice sender</Button>}
      </div>
      <p className="text-xs text-muted" role="status">{now.running ? "Running" : "Not running"}{now.said && `: ${now.said}`}{!now.running && !mic && ". Choose a microphone above to key by voice as well"}</p>
      <details className="text-xs text-muted">
        <summary className="cursor-pointer">Start it from a terminal instead</summary>
        <code className="select-all break-all font-mono">{senderCommand(view.messages)}</code>
      </details>
      {problem && <p role="alert" className="text-xs text-amber">{problem}</p>}
    </section>
  )
}
