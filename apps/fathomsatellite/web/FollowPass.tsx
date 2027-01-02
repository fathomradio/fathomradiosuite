import { Button, RadioPicker } from "@fathom/ui"
import { useEffect, useState } from "react"
import { active, ASK_S, follows, listenOffset, loggedName, modeFor, noUplink, recorded, RADIO_MODES, transmitterAt, uplinkFor, uplinkModeFor, type Follow } from "./follow.ts"
import { shiftFor, type Converters } from "./converter.ts"
import { span, type Pass } from "./passes.ts"
import { chooseRadio, inputs, radios, type Ask, type Inputs } from "./remote.ts"
import type { Observer } from "./search.ts"
import { readerFor, toneIn, type Transmitter } from "./transmitters.ts"

type Send = (what: Ask) => Promise<string>

/** Always in sight while something is lent, whatever is selected. */
export function FollowBar({ follow, send }: { follow: Follow; send: Send }) {
  if (follow.phase === "idle") return null
  return (
    <p className="flex flex-wrap items-center gap-3 py-2">
      <span className={active(follow) ? "font-medium text-foam" : ""}>{follows(follow)}{follow.recording && ` ${recorded(follow.recording)}`}</span>
      {(follow.phase === "waiting" || follow.phase === "following") && follow.uplinkDialHz !== null && <Button size="sm" variant="outline" onClick={() => void send({ do: "recenter" })}>Recenter</Button>}
      {active(follow) && <Button size="sm" variant="outline" onClick={() => void send({ do: "stopFollowing" })}>Stop</Button>}
    </p>
  )
}

/** Borrow the station's receiver and rotator for the selected pass. */
export function FollowPass({ pass, follow, elements, home, downlink, list, converters, clockS, now, field, onClock, send }: {
  pass: Pass
  follow: Follow
  /** The elements in use, OMM JSON. */
  elements: () => string
  home: Observer
  downlink: number | undefined
  list: readonly Transmitter[]
  converters: Converters
  /** How exact the operator says this computer's clock is, seconds. */
  clockS: number | null
  now: number
  field: string
  onClock: (s: number | null) => void
  send: Send
}) {
  const [radio, setRadio] = useState(true)
  const [rotator, setRotator] = useState(false)
  const from = downlink === undefined ? undefined : transmitterAt(list, downlink)
  const [mode, setMode] = useState<string | null>(null)
  const [up, setUp] = useState(false)
  const [upMode, setUpMode] = useState<string | null>(null)
  const [tone, setTone] = useState<string | null>(null)
  const [once, setOnce] = useState(false)
  const [tape, setTape] = useState(false)
  const [sound, setSound] = useState<Inputs | null>(null)
  /** A sound input, or null for the receive stream. */
  const [input, setInput] = useState<string | null>("")
  const [mute, setMute] = useState(true)
  const [aside, setAside] = useState(false)
  const [reader, setReader] = useState<string | null>(null)
  const [said, setSaid] = useState("")
  useEffect(() => {
    if (tape) void inputs().then(setSound, () => setSound(null))
  }, [tape])
  const reads = readerFor(from)
  const down = mode ?? modeFor(from)
  const beside = listenOffset(from, down)
  const why = noUplink(from)
  const sends = radio && up && !why
  const lower = downlink ? shiftFor(converters.receive, from?.downlink ?? [downlink, downlink]) : 0
  const upLower = shiftFor(converters.transmit, from?.uplink)
  const sending = downlink ? uplinkFor(from, downlink) : undefined
  const toneText = tone ?? toneIn(from?.description ?? "")?.toFixed(1) ?? ""
  const toneHz = toneText.trim() ? Number(toneText) : null
  const early = pass.start - now - ASK_S
  const start = async () => {
    setSaid(await send({
      do: "follow", pass: {
        elements: elements(), home, start: pass.start, end: pass.end,
        downlinkHz: radio ? downlink ?? null : null, passband: radio ? from?.downlink ?? null : null,
        mode: radio ? down || null : null, listenOffsetHz: radio ? beside : 0, rotator, clockS,
        uplink: sends ? { band: from!.uplink!, inverting: from!.inverting, mode: (upMode ?? uplinkModeFor(from, down)) || null, toneHz, once } : null,
        converter: [radio ? lower : 0, sends ? upLower : 0],
        record: tape ? { input, muteKeyed: mute, noiseAside: aside, decoder: (reader ?? reads?.name ?? "").trim() } : null,
        decoder: reads?.mode ?? null,
      },
    }))
  }
  const missing = !radio && !rotator ? "Choose the receiver, the antenna or both."
    : radio && !downlink ? "Select a downlink under Transmitters first."
    : sends && toneHz !== null && !(toneHz >= 67 && toneHz <= 254.1) ? "A CTCSS tone is between 67.0 and 254.1 Hz. Leave it empty for none."
    : clockS === null ? "Enter how accurate this computer's clock is."
    : early > 0 ? `You can start in ${span(early)}. Tracking runs for at most 30 minutes.` : ""
  const modes = [<option key="" value="">Do not change</option>, ...Object.entries(RADIO_MODES).map(([m, name]) => <option key={m} value={m}>{name}</option>)]
  return (
    <details className="text-sm">
      <summary className="font-medium">Track this pass</summary>
      <div className="flex flex-col gap-2 py-1">
        <p className="text-xs text-muted">Follows Doppler with your receiver and points your antenna, once you press Allow on the Station page. It never keys the radio. You can turn the dial at any time, and tracking continues from there.</p>
        <RadioPicker field={field} look={radios} choose={chooseRadio} disabled={active(follow)} />
        <label className="flex items-center gap-1"><input type="checkbox" checked={radio} onChange={e => setRadio(e.target.checked)} /> Tune the receiver{downlink ? ` to ${(downlink / 1e6).toFixed(4)} MHz` : ""}</label>
        {radio && downlink && lower !== 0 && <p className="text-xs text-muted">Through your converter, the radio tunes near {((downlink - lower) / 1e6).toFixed(4)} MHz.</p>}
        {radio && (
          <label className="flex flex-col gap-1 text-xs text-muted">Mode
            <select className={field} value={down} onChange={e => setMode(e.target.value)}>{modes}</select>
            {beside !== 0 && <span>The dial goes {Math.abs(beside)} Hz {beside < 0 ? "below" : "above"} the beacon, so you hear it as a tone.</span>}
          </label>
        )}
        {radio && downlink && (why ? <p className="text-xs text-muted">The transmit frequency is not changed. {why}</p> : (
          <>
            <label className="flex items-center gap-1"><input type="checkbox" checked={up} onChange={e => setUp(e.target.checked)} /> Also set the transmit frequency (split)</label>
            {up && (
              <fieldset className="flex flex-wrap items-end gap-3 pl-5">
                <label className="flex flex-col gap-1 text-xs text-muted">Transmit mode
                  <select className={field} value={upMode ?? uplinkModeFor(from, down)} onChange={e => setUpMode(e.target.value)}>{modes}</select>
                </label>
                <label className="flex flex-col gap-1 text-xs text-muted">CTCSS tone, Hz
                  <input className={`${field} w-20 font-mono`} inputMode="decimal" value={toneText} maxLength={5} placeholder="none" onChange={e => setTone(e.target.value)} />
                </label>
                <label className="flex items-center gap-1"><input type="checkbox" checked={once} onChange={e => setOnce(e.target.checked)} /> Set it once, and again when I press Recenter</label>
                {sending !== undefined && upLower !== 0 && <p className="w-full text-xs text-muted">Through your converter, {(sending / 1e6).toFixed(4)} MHz is transmitted with the radio near {((sending - upLower) / 1e6).toFixed(4)} MHz. Check the drive power that the converter takes first.</p>}
                <p className="w-full text-xs text-muted">You key the radio yourself. Nothing is changed while it transmits, and afterwards the split, mode and tone are set back. The station needs <code>--arm-tx</code> for this. Check the satellite's schedule and what your license allows first.</p>
              </fieldset>
            )}
          </>
        ))}
        <label className="flex items-center gap-1"><input type="checkbox" checked={rotator} onChange={e => setRotator(e.target.checked)} /> Point the antenna</label>
        <label className="flex items-center gap-1"><input type="checkbox" checked={tape} onChange={e => setTape(e.target.checked)} /> Record the pass</label>
        {tape && (
          <fieldset className="flex flex-wrap items-end gap-3 pl-5">
            <label className="flex flex-col gap-1 text-xs text-muted">Record from
              <select className={`${field} max-w-60`} value={input === null ? "stream" : `in ${input}`} onChange={e => setInput(e.target.value === "stream" ? null : e.target.value.slice(3))}>
                <option value="in ">Default audio input</option>
                {sound?.inputs.map(i => <option key={i.id} value={`in ${i.id}`}>{i.label}</option>)}
                <option value="stream">FathomSDR receive stream{sound ? `, ${sound.stream}` : ""}</option>
              </select>
            </label>
            <label className="flex flex-col gap-1 text-xs text-muted">Expected signal
              <input className={`${field} w-56`} value={reader ?? reads?.name ?? ""} maxLength={80} placeholder="voice" onChange={e => setReader(e.target.value)} />
            </label>
            <label className="flex items-center gap-1"><input type="checkbox" checked={mute} onChange={e => setMute(e.target.checked)} /> Record silence while I transmit</label>
            {down.endsWith("FM") && <label className="flex items-center gap-1"><input type="checkbox" checked={aside} onChange={e => setAside(e.target.checked)} /> Put it into <code>noise-only</code> if it is only noise</label>}
            <p className="w-full text-xs text-muted">Records from rise until tracking ends. The file stays on this computer{sound ? <>, in <code className="break-all">{sound.folder}</code></> : ""}. Choose the input connected to your receiver, not your microphone.
              {reads?.mode && " You can decode it later in FathomDigital."}{sound?.error && ` The audio inputs could not be listed: ${sound.error}`}</p>
          </fieldset>
        )}
        {reads?.mode && <p className="text-xs text-muted">FathomDigital can switch to <code>{reads.mode}</code> for this pass and back afterwards. Turn that on in FathomDigital, under Frequency.</p>}
        <label className="flex flex-col gap-1 text-xs text-muted">This computer's clock is accurate to, seconds
          <input type="number" step="any" min={0} max={60} className={`${field} w-24`} defaultValue={clockS ?? ""} placeholder="0.5"
            onChange={e => { const v = e.target.valueAsNumber; onClock(v >= 0 && v <= 60 ? v : null) }} />
        </label>
        <div><Button size="sm" variant="outline" disabled={missing !== "" || active(follow)} onClick={() => void start()}>Start tracking</Button></div>
        {missing && <p className="text-xs text-muted">{missing}</p>}
        {said && <p role="alert" className="text-xs text-amber">{said}</p>}
      </div>
    </details>
  )
}

const blank = { partner: "", partnerGrid: "" }

/** Check a contact and hand it to the logger. */
export function LogContact({ id, name, call, grid, downlink, list, now, field, onCall, send }: {
  id: number
  name: string
  call: string
  grid: string
  downlink: number | undefined
  list: readonly Transmitter[]
  now: number
  field: string
  onCall: (call: string) => void
  send: Send
}) {
  const from = downlink === undefined ? undefined : transmitterAt(list, downlink)
  const up = downlink === undefined ? undefined : uplinkFor(from, downlink)
  const text = (hz: number | undefined) => hz ? (hz / 1e6).toFixed(4) : ""
  const usual = { satellite: loggedName(name), mode: { fm: "FM", cw: "CW" }[from?.kind as "fm" | "cw"] ?? "SSB", up: text(up), down: text(downlink) }
  const [typed, setTyped] = useState<Partial<typeof usual>>({})
  const [other, setOther] = useState(blank)
  /** When the contact began. It stays while the rest is typed, so sending again is the same contact. */
  const [utc, setUtc] = useState<number | null>(null)
  const [said, setSaid] = useState("")
  const [good, setGood] = useState(false)
  const has = { ...usual, ...typed }
  const input = (label: string, value: string, change: (v: string) => void, width = "w-28") => (
    <label className="flex flex-col gap-1 text-xs text-muted">{label}
      <input className={`${field} ${width} font-mono`} value={value} maxLength={30} spellCheck={false} autoComplete="off" onChange={e => { setSaid(""); change(e.target.value) }} />
    </label>
  )
  const set = (key: keyof typeof usual) => (v: string) => setTyped(old => ({ ...old, [key]: v }))
  const hz = (mhz: string) => Math.max(0, Math.round(Number(mhz) * 1e6) || 0)
  const send1 = async () => {
    const wrong = await send({
      do: "log", contact: {
        utc: utc ?? Math.floor(now), satellite: has.satellite, catalogId: id, mode: has.mode, uplinkHz: hz(has.up), downlinkHz: hz(has.down),
        station: call, stationGrid: grid.trim().slice(0, 6), ...other,
      },
    })
    setGood(!wrong)
    setSaid(wrong || `${other.partner.toUpperCase()} was sent to FathomLogger.`)
    if (wrong) return
    setOther(blank)
    setUtc(null)
  }
  return (
    <details className="text-sm">
      <summary className="font-medium">Log a contact</summary>
      <form className="flex flex-wrap items-end gap-2 py-1" onSubmit={e => { e.preventDefault(); void send1() }}>
        {input("Call", other.partner, v => { setOther(o => ({ ...o, partner: v })); setUtc(u => v ? u ?? Math.floor(now) : null) })}
        {input("Grid", other.partnerGrid, v => setOther(o => ({ ...o, partnerGrid: v })), "w-20")}
        {input("Satellite", has.satellite, set("satellite"))}
        {input("Mode", has.mode, set("mode"), "w-20")}
        {input("Uplink, MHz", has.up, set("up"))}
        {input("Downlink, MHz", has.down, set("down"))}
        {input("My callsign", call, onCall)}
        <Button size="sm" variant="outline" type="submit" disabled={!other.partner.trim() || !call.trim()}>Log contact</Button>
      </form>
      <p className="text-xs text-muted">{utc === null ? "The start time is set when you begin to type the call." : `Started ${new Date(utc * 1000).toISOString().slice(11, 19)} UTC.`} FathomLogger must be running and connected to the station.</p>
      {said && <p role={good ? "status" : "alert"} className={`text-xs ${good ? "" : "text-amber"}`}>{said}</p>}
    </details>
  )
}
