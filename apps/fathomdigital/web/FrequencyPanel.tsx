import { useState } from "react"
import { Button, cn, RadioPicker } from "@fathom/ui"
import type { Backend, RadioView } from "./api.ts"
import { EVENT_SHOWS, type EventShow } from "./events.ts"
import { FIELD } from "./Layer.tsx"
import { PowerLine } from "./PowerLine.tsx"
import { bandOf, bandsOf, dialText, drop, PLAN_MODES, placeAt, placesFor, planMode, put, REGIONS, rigMode, USUAL, whyNot, type Place, type Plan, type PlanMode, type Region } from "./plan.ts"
import { STEPS_HZ, type Settings } from "./settings.ts"

type Draft = { id: string | null; mhz: string; rig: string; region: Region; note: string; main: boolean }
const EMPTY: Draft = { id: null, mhz: "", rig: "USB", region: "", note: "", main: false }
const mhzText = (hz: number) => String(hz / 1e6)

/** Tune the station's radio, and edit where each mode is usually found. */
export function FrequencyPanel({ backend, sending, radio, plan, onPlan, settings, onSettings, onProblem }: {
  backend: Pick<Backend, "tune" | "radios" | "chooseRadio" | "radioPower">
  sending: boolean
  radio: RadioView | null
  plan: Plan
  onPlan: (plan: Plan) => void
  settings: Settings
  onSettings: (change: Partial<Settings>) => void
  onProblem: (why: string) => void
}) {
  const [mode, setMode] = useState<PlanMode>(planMode(settings.mode) ?? "ft8")
  const [typed, setTyped] = useState("")
  const [draft, setDraft] = useState<Draft>(EMPTY)
  const places = placesFor(plan, mode, settings.region)
  const ready = !!radio?.connected && !radio.stale
  const go = (hz: number, rig = "") => backend.tune(hz, rigMode(rig, radio?.mode ?? "")).catch((e) => onProblem(String(e)))
  const here = radio?.hz ? placeAt(places, radio.hz).here : null
  const typedHz = Math.round(Number(typed.replace(",", ".")) * 1e6)
  const made = { hz: Math.round(Number(draft.mhz.replace(",", ".")) * 1e6), rig: draft.rig.trim().toUpperCase() }
  const wrong = draft.mhz ? whyNot(made) : null
  return (
    <>
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={settings.radio} onChange={(e) => onSettings({ radio: e.target.checked })} />
        Show and tune the radio of this computer’s station
      </label>
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={settings.scope} onChange={(e) => onSettings({ scope: e.target.checked })} />
        Show a scope of the band above the waterfall
      </label>
      <RadioPicker className="text-sm" field={FIELD} look={backend.radios} choose={backend.chooseRadio} />
      {settings.radio && (
        <label className="flex items-center gap-2 text-sm">
          <input type="checkbox" checked={settings.followDial} onChange={(e) => onSettings({ followDial: e.target.checked })} />
          Change the mode when the radio is tuned to a frequency of the list below
        </label>
      )}
      {settings.radio && (
        <label className="flex items-center gap-2 text-sm">
          <input type="checkbox" checked={settings.followPass} onChange={(e) => onSettings({ followPass: e.target.checked })} />
          Listen in the right mode while FathomSatellite follows a pass, and go back afterwards
        </label>
      )}
      {settings.radio && (
        <label className="flex items-center gap-2 text-sm">
          Show what happens at the station over the waterfall
          <select className={FIELD} value={settings.events} onChange={(e) => onSettings({ events: e.target.value as EventShow })}>
            {Object.entries(EVENT_SHOWS).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
          </select>
        </label>
      )}
      {settings.radio && (
        <section aria-label="Radio" className="flex flex-col gap-3 rounded border border-line p-3">
          <p className="flex flex-wrap items-baseline gap-3" role="status">
            <span className="font-mono text-xl">{radio?.hz ? dialText(radio.hz) : "–"}</span>
            <span className="text-sm">{radio?.mode}</span>
            {settings.secondDial && <span className="text-xs text-muted">{radio?.second ? `Second dial, ${radio.second.vfo}` : "Second dial"}</span>}
            <span className={cn("text-xs", radio?.why || radio?.stale ? "text-amber" : "text-muted")}>
              {radio?.why ?? (radio?.stale ? "The radio does not answer" : radio?.hz ? (bandOf(radio.hz) ?? "Outside the amateur bands") : "Waiting for the station")}
            </span>
          </p>
          {settings.secondDial && <Button size="sm" variant="outline" className="self-start" onClick={() => onSettings({ secondDial: false })}>Use primary dial</Button>}
          <div className="flex flex-wrap items-center gap-2 text-sm">
            <Button size="sm" variant="outline" disabled={!ready} aria-label={`Down ${settings.stepHz} Hz`} onClick={() => go(radio!.hz - settings.stepHz)}>−</Button>
            <select aria-label="Dial step" className={FIELD} value={settings.stepHz} onChange={(e) => onSettings({ stepHz: Number(e.target.value) })}>
              {STEPS_HZ.map((s) => <option key={s} value={s}>{s} Hz</option>)}
            </select>
            <Button size="sm" variant="outline" disabled={!ready} aria-label={`Up ${settings.stepHz} Hz`} onClick={() => go(radio!.hz + settings.stepHz)}>+</Button>
            <form className="ml-auto flex items-center gap-2" onSubmit={(e) => {
              e.preventDefault()
              if (ready && !whyNot({ hz: typedHz, rig: "" })) void go(typedHz).then(() => setTyped(""))
            }}>
              <input aria-label="Dial in MHz" placeholder="MHz" inputMode="decimal" className={cn(FIELD, "w-28 font-mono")} value={typed} onChange={(e) => setTyped(e.target.value)} />
              <Button size="sm" type="submit" disabled={!ready || !typed || !!whyNot({ hz: typedHz, rig: "" })}>Tune</Button>
            </form>
          </div>
          {ready && <PowerLine backend={backend} busy={sending} />}
        </section>
      )}
      <div className="flex flex-wrap items-center gap-2 text-sm">
        <select aria-label="Frequencies of" className={FIELD} value={mode} onChange={(e) => {
          setMode(e.target.value as PlanMode)
          setDraft(EMPTY)
        }}>
          {Object.entries(PLAN_MODES).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
        </select>
        <select aria-label="Region" className={cn(FIELD, "min-w-48 flex-1")} value={settings.region} onChange={(e) => onSettings({ region: e.target.value as Region })}>
          {Object.entries(REGIONS).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
        </select>
      </div>
      {settings.radio && (
        <div role="group" aria-label={`Tune to ${PLAN_MODES[mode]} on`} className="flex flex-wrap gap-1">
          {bandsOf(places).map(({ band, place }) => (
            <Button key={band} size="sm" variant={here?.id === place.id ? "default" : "outline"} disabled={!ready} title={`${dialText(place.hz)} ${place.rig}`} onClick={() => go(place.hz, place.rig)}>{band}</Button>
          ))}
        </div>
      )}
      <ul aria-label={`${PLAN_MODES[mode]} frequencies`} className="divide-y divide-line text-sm">
        {places.map((p) => (
          <li key={p.id} className="flex items-center gap-2 py-1">
            <span className="min-w-0 flex-1">
              <span className="font-mono">{dialText(p.hz)}</span> {p.rig}
              <span className="block truncate text-xs text-muted">{[bandOf(p.hz), p.main && "main frequency", p.region && `region ${p.region}`, p.note, p.own && "yours"].filter(Boolean).join(" · ")}</span>
            </span>
            <Button size="sm" variant="ghost" aria-label={`Change ${dialText(p.hz)}`} onClick={() => setDraft({ id: p.id, mhz: mhzText(p.hz), rig: p.rig, region: p.region, note: p.note, main: p.main })}>Change</Button>
            <Button size="sm" variant="ghost" aria-label={`Remove ${dialText(p.hz)}`} onClick={() => onPlan(drop(plan, p.id))}>Remove</Button>
          </li>
        ))}
        {!places.length && <li className="py-2 text-muted">No frequencies for {PLAN_MODES[mode]}.</li>}
      </ul>
      <form aria-label={draft.id ? "Change a frequency" : "Add a frequency"} className="flex flex-col gap-2 rounded border border-line p-3 text-sm" onSubmit={(e) => {
        e.preventDefault()
        if (!draft.mhz || wrong) return
        const place: Place = { id: draft.id ?? crypto.randomUUID(), mode, ...made, region: draft.region, note: draft.note.trim().slice(0, 80), main: draft.main }
        onPlan(put(plan, place))
        setDraft(EMPTY)
      }}>
        <div className="grid grid-cols-2 gap-2">
          <label className="flex flex-col text-xs text-muted">MHz
            <input className={cn(FIELD, "font-mono")} inputMode="decimal" value={draft.mhz} aria-invalid={!!wrong} onChange={(e) => setDraft({ ...draft, mhz: e.target.value })} />
          </label>
          <label className="flex flex-col text-xs text-muted">Radio’s mode
            <input className={FIELD} placeholder="Leave as it is" value={draft.rig} onChange={(e) => setDraft({ ...draft, rig: e.target.value })} />
          </label>
          <label className="flex flex-col text-xs text-muted">Region
            <select className={FIELD} value={draft.region} onChange={(e) => setDraft({ ...draft, region: e.target.value as Region })}>
              {Object.entries(REGIONS).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
            </select>
          </label>
          <label className="flex flex-col text-xs text-muted">Note
            <input className={FIELD} maxLength={80} value={draft.note} onChange={(e) => setDraft({ ...draft, note: e.target.value })} />
          </label>
        </div>
        <label className="flex items-center gap-2"><input type="checkbox" checked={draft.main} onChange={(e) => setDraft({ ...draft, main: e.target.checked })} />Main frequency on its band</label>
        {wrong && <p className="text-xs text-amber">{wrong}</p>}
        <div className="flex gap-2">
          <Button size="sm" type="submit" disabled={!draft.mhz || !!wrong}>{draft.id ? "Save" : "Add"}</Button>
          {draft.id && <Button size="sm" type="button" variant="ghost" onClick={() => setDraft(EMPTY)}>Cancel</Button>}
        </div>
      </form>
      <Button size="sm" variant="ghost" className="self-start" disabled={plan === USUAL} onClick={() => onPlan([...plan.filter((p) => p.mode !== mode), ...USUAL.filter((p) => p.mode === mode)].sort((a, b) => a.hz - b.hz))}>
        Restore default {PLAN_MODES[mode]} frequencies
      </Button>
      <p className="text-xs text-muted">These are places stations use by habit. Check your license and band plan before you send.</p>
    </>
  )
}
