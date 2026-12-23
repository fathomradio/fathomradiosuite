import { Button } from "@fathom/ui"
import { useState } from "react"
import { active, ASK_S, follows, loggedName, modeFor, transmitterAt, uplinkFor, type Follow } from "./follow.ts"
import { span, type Pass } from "./passes.ts"
import type { Ask } from "./remote.ts"
import type { Observer } from "./search.ts"
import type { Transmitter } from "./transmitters.ts"

type Send = (what: Ask) => Promise<string>

/** Always in sight while something is lent, whatever is selected. */
export function FollowBar({ follow, send }: { follow: Follow; send: Send }) {
  if (follow.phase === "idle") return null
  return (
    <p className="flex flex-wrap items-center gap-3 py-2">
      <span className={active(follow) ? "font-medium text-foam" : ""}>{follows(follow)}</span>
      {active(follow) && <Button size="sm" variant="outline" onClick={() => void send({ do: "stopFollowing" })}>Stop</Button>}
    </p>
  )
}

/** Borrow the station's receiver and rotator for the selected pass. */
export function FollowPass({ pass, follow, elements, home, downlink, list, clockS, now, field, onClock, send }: {
  pass: Pass
  follow: Follow
  /** The elements in use, OMM JSON. */
  elements: () => string
  home: Observer
  downlink: number | undefined
  list: readonly Transmitter[]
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
  const [said, setSaid] = useState("")
  const early = pass.start - now - ASK_S
  const start = async () => {
    setSaid(await send({
      do: "follow", pass: {
        elements: elements(), home, start: pass.start, end: pass.end,
        downlinkHz: radio ? downlink ?? null : null, passband: radio ? from?.downlink ?? null : null,
        mode: radio ? (mode ?? modeFor(from)) || null : null, rotator, clockS,
      },
    }))
  }
  const missing = !radio && !rotator ? "Choose the receiver, the antenna or both."
    : radio && !downlink ? "Choose a downlink below first."
    : clockS === null ? "Say how exact this computer's clock is."
    : early > 0 ? `Can be asked in ${span(early)}. The station lends for at most 30 minutes.` : ""
  return (
    <details className="text-sm">
      <summary className="font-medium">Follow this pass</summary>
      <div className="flex flex-col gap-2 py-1">
        <p className="text-xs text-muted">The station lends its receiver and antenna once you allow it on the station's panel. It never transmits. Turn the dial at any time, and it goes on from there.</p>
        <label className="flex items-center gap-1"><input type="checkbox" checked={radio} onChange={e => setRadio(e.target.checked)} /> Tune the receiver{downlink ? ` to ${(downlink / 1e6).toFixed(4)} MHz` : ""}</label>
        {radio && (
          <label className="flex flex-col gap-1 text-xs text-muted">Mode
            <select className={field} value={mode ?? modeFor(from)} onChange={e => setMode(e.target.value)}>
              <option value="">Leave it</option>{["USB", "LSB", "CW", "FM"].map(m => <option key={m}>{m}</option>)}
            </select>
          </label>
        )}
        <label className="flex items-center gap-1"><input type="checkbox" checked={rotator} onChange={e => setRotator(e.target.checked)} /> Turn the antenna</label>
        <label className="flex flex-col gap-1 text-xs text-muted">This computer's clock is right to within, s
          <input type="number" step="any" min={0} max={60} className={`${field} w-24`} defaultValue={clockS ?? ""} placeholder="0.5"
            onChange={e => { const v = e.target.valueAsNumber; onClock(v >= 0 && v <= 60 ? v : null) }} />
        </label>
        <div><Button size="sm" variant="outline" disabled={missing !== "" || active(follow)} onClick={() => void start()}>Ask the station</Button></div>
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
    setSaid(wrong || `${other.partner.toUpperCase()} went to the logger.`)
    if (wrong) return
    setOther(blank)
    setUtc(null)
  }
  return (
    <details className="text-sm">
      <summary className="font-medium">Log a contact</summary>
      <form className="flex flex-wrap items-end gap-2 py-1" onSubmit={e => { e.preventDefault(); void send1() }}>
        {input("Their call", other.partner, v => { setOther(o => ({ ...o, partner: v })); setUtc(u => v ? u ?? Math.floor(now) : null) })}
        {input("Their grid", other.partnerGrid, v => setOther(o => ({ ...o, partnerGrid: v })), "w-20")}
        {input("Satellite", has.satellite, set("satellite"))}
        {input("Mode", has.mode, set("mode"), "w-20")}
        {input("Up, MHz", has.up, set("up"))}
        {input("Down, MHz", has.down, set("down"))}
        {input("Your call", call, onCall)}
        <Button size="sm" variant="outline" type="submit" disabled={!other.partner.trim() || !call.trim()}>Send to the logger</Button>
      </form>
      <p className="text-xs text-muted">{utc === null ? "The time is taken when you begin to type their call." : `Began ${new Date(utc * 1000).toISOString().slice(11, 19)} UTC.`} FathomLogger must be connected to the station.</p>
      {said && <p role={good ? "status" : "alert"} className={`text-xs ${good ? "" : "text-amber"}`}>{said}</p>}
    </details>
  )
}
