import { useEffect, useState, type ReactNode } from "react"
import { ArrangePanels, Button, DisplaySettings, SettingsGroup, SettingsRow, SidePanel, StationOffer, UpdatePanel, type Zoom } from "@fathom/ui"
import { isThemeName } from "@fathom/theme"
import { BUILT_IN_PALETTES, PALETTES_KEY, readUserPalettes } from "@fathom/waterfall"

import type { Backend, Depth, Detail, MacroChange, Macros } from "./api.ts"
import { CardGain } from "./CardGain.tsx"
import { FIELD } from "./Layer.tsx"
import { PANELS, type Workspace } from "./panels.ts"
import { GUIDES_S, LOWS_HZ, SPEEDS } from "./raster.ts"
import { DEPTHS, DETAILS, fileName, FLOORS_DB, GAIN_DB, hasOwnSound, isLocal, MAX_TX_S, MODES, ownSound, RECORD_MIN, SPANS_DB, topsOf, type Settings } from "./settings.ts"

const TABS = [
  { id: "station", label: "Station" }, { id: "radio", label: "Radio" }, { id: "audio", label: "Audio" }, { id: "decode", label: "Decoding" },
  { id: "waterfall", label: "Waterfall" }, { id: "display", label: "Display" }, { id: "system", label: "System" },
] as const
type Tab = (typeof TABS)[number]["id"]

const WIDE = `${FIELD} w-56`
const STATION = [["mycall", "My callsign", "N0CALL"], ["mygrid", "My grid square", "FN31"], ["myname", "My name", ""]] as const

function Check({ on, disabled, title, onChange, children }: { on: boolean; disabled?: boolean; title?: string; onChange: (on: boolean) => void; children: ReactNode }) {
  return <label className="flex items-center gap-2" title={title}><input type="checkbox" checked={on} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />{children}</label>
}

/** The operator's own details. They are kept with the messages to transmit. */
function StationFields({ backend }: { backend: Backend }) {
  const [macros, setMacros] = useState<Macros>({ station: {}, texts: {} })
  const [problem, setProblem] = useState("")
  useEffect(() => { backend.macros(null).then(setMacros, (e) => setProblem(String(e))) }, [backend])
  const change = async (what: MacroChange) => {
    setProblem("")
    try {
      setMacros(await backend.macros(what))
      return true
    } catch (e) {
      setProblem(String(e))
      return false
    }
  }
  return (
    <>
      {STATION.map(([field, label, example]) => (
        <SettingsRow key={field} label={label}>
          <input
            key={macros.station[field]} aria-label={label} placeholder={example} className={`${WIDE} font-mono`} maxLength={32} spellCheck={false} defaultValue={macros.station[field] ?? ""}
            onBlur={(e) => e.target.value.trim() !== (macros.station[field] ?? "") && change({ op: "station", field, value: e.target.value })}
          />
        </SettingsRow>
      ))}
      <StationOffer
        ask={backend.stationIdentity} own={{ call: macros.station.mycall ?? "", grid: macros.station.mygrid ?? "" }}
        onUse={async ({ call, grid }) => {
          if (call && !(await change({ op: "station", field: "mycall", value: call }))) return
          if (grid) await change({ op: "station", field: "mygrid", value: grid })
        }}
      />
      {problem && <p role="alert" className="text-amber">{problem}</p>}
      <p className="text-xs text-muted">Used in your messages, in contacts you log, and for distances on the map.</p>
    </>
  )
}

export function SettingsPanel({ backend, settings, onSettings, zoom, space, onSpace, onClose }: {
  backend: Backend
  settings: Settings
  onSettings: (change: Partial<Settings>) => void
  zoom: Zoom | null
  space: Workspace
  onSpace: (next: Workspace) => void
  onClose: () => void
}) {
  const [tab, setTab] = useState<Tab>("station")
  const [{ inputs, outputs, streams }, setDevices] = useState<Awaited<ReturnType<Backend["soundDevices"]>>>({ inputs: [], outputs: [], streams: [] })
  const [rigctld, setRigctld] = useState(settings.rigctld ?? "127.0.0.1:4532")
  const chosen = settings.output?.kind === "device" ? settings.output.name : null
  const [problem, setProblem] = useState("")
  const [stream, setStream] = useState(settings.stream)
  useEffect(() => {
    backend.soundDevices().then(setDevices, (e) => setProblem(String(e)))
  }, [backend])
  const pickFolder = async () => {
    try {
      const pictureFolder = await backend.pickFolder()
      if (pictureFolder) onSettings({ pictureFolder })
    } catch (e) {
      setProblem(String(e))
    }
  }
  const modeName = MODES.flatMap((f) => f.modes).find((m) => m.id === settings.mode)!.name
  const pick = (label: string, key: "topHz" | "lowHz" | "speed" | "floorDb" | "spanDb" | "guideS" | "recordMin" | "maxTxS", options: readonly number[], text: (v: number) => string, hint?: string) => (
    <SettingsRow label={label} hint={hint}>
      <select aria-label={label} className={WIDE} value={settings[key]} onChange={(e) => onSettings({ [key]: Number(e.target.value) })}>
        {options.map((v) => <option key={v} value={v}>{text(v)}</option>)}
      </select>
    </SettingsRow>
  )
  return (
    <SidePanel title="Settings" onClose={onClose} tabs={TABS} tab={tab} onTab={setTab}>
      {problem && <p role="alert" className="text-amber">{problem}</p>}
      {tab === "station" && <>
        <SettingsGroup title="My station"><StationFields backend={backend} /></SettingsGroup>
        <SettingsGroup title="Sharing with other Fathom apps">
          <Check on={settings.share} onChange={(share) => onSettings({ share })}>Share decoded stations with FathomLogger and the map</Check>
          <p className="text-xs text-muted">Sends FT8 and FT4 messages, callsigns heard in PSK and RTTY, and packet positions to the station on this computer. Nothing leaves this computer.</p>
          <Check on={settings.followPicks} disabled={!settings.radio} onChange={(followPicks) => onSettings({ followPicks })}>Highlight the station I select in another Fathom app</Check>
          <p className="text-xs text-muted">{settings.radio ? "Its messages stand out, and its call fills an empty contact. Nothing is transmitted." : "This needs the station's radio. Turn it on under Frequency."}</p>
          <Check on={settings.markers} onChange={(markers) => onSettings({ markers })}>Show FathomLogger spots on the waterfall and the band scope</Check>
        </SettingsGroup>
      </>}
      {tab === "radio" && <>
        <SettingsGroup title="Transmitting">
          <p className="text-muted">Fathom Station controls the transmitter, and you have to allow transmitting there. The radio transmits only when you press Transmit, Send or Connect.</p>
          <SettingsRow label="Time limit" hint="A longer message is not transmitted.">
            <select aria-label="Time limit" className={WIDE} value={settings.maxTxS} onChange={(e) => onSettings({ maxTxS: Number(e.target.value) })}>
              {MAX_TX_S.map((s) => <option key={s} value={s}>{s < 120 ? `${s} seconds` : `${s / 60} minutes`}</option>)}
            </select>
          </SettingsRow>
          <Check on={settings.announce} title="1.6 s of tones from which other programs learn the mode and the audio frequency. Modes without an ID are sent as they are." onChange={(announce) => onSettings({ announce })}>Send a mode ID (RSID) before each message</Check>
        </SettingsGroup>
        <SettingsGroup title="Without Fathom Station">
          <Check on={settings.rigctld !== null} onChange={(on) => onSettings({ rigctld: on && isLocal(rigctld) ? rigctld : null })}>Control the transmitter through rigctld (Hamlib)</Check>
          <SettingsRow label="Address of rigctld">
            <input
              aria-label="Address of rigctld" className={`${WIDE} font-mono`} value={rigctld} aria-invalid={!isLocal(rigctld)}
              onChange={(e) => {
                setRigctld(e.target.value)
                if (settings.rigctld !== null && isLocal(e.target.value)) onSettings({ rigctld: e.target.value })
              }}
            />
          </SettingsRow>
        </SettingsGroup>
      </>}
      {tab === "audio" && <>
        <SettingsGroup title="Receive audio">
          <SettingsRow label="Source" hint={settings.source === "test" ? "Made on this computer, to try the app without a radio." : undefined}>
            <select aria-label="Source" className={WIDE} value={settings.source} onChange={(e) => onSettings({ source: e.target.value as Settings["source"] })}>
              <option value="device">Audio input</option>
              <option value="stream">Another Fathom app</option>
              <option value="test">Test signals</option>
            </select>
          </SettingsRow>
          {settings.source === "device" && (
            <SettingsRow label="Audio input" hint="Choose the input connected to your radio.">
              <select aria-label="Audio input" className={WIDE} value={settings.device ?? ""} onChange={(e) => onSettings({ device: e.target.value || null })}>
                <option value="">System default</option>
                {settings.device && !inputs.some((i) => i.label === settings.device) && <option value={settings.device}>{settings.device} (not found)</option>}
                {inputs.map((i) => <option key={i.label} value={i.label}>{i.label}</option>)}
              </select>
            </SettingsRow>
          )}
          {settings.source === "stream" && (
            <SettingsRow label="Receive stream" hint="Audio that FathomSDR or another app offers on this computer.">
              <select aria-label="Receive stream" className={WIDE} value={settings.streamName ?? ""} onChange={(e) => onSettings({ streamName: e.target.value || null })}>
                <option value="">At the address below</option>
                {settings.streamName && !streams.some((s) => s.name === settings.streamName) && <option value={settings.streamName}>{settings.streamName} (not running)</option>}
                {streams.map((s) => <option key={s.name} value={s.name}>{s.name}, {s.from}, {s.rate_hz} Hz</option>)}
              </select>
            </SettingsRow>
          )}
          {settings.source === "stream" && settings.streamName === null && (
            <SettingsRow label="Stream address">
              <input
                aria-label="Stream address" className={`${WIDE} font-mono`} value={stream} aria-invalid={!isLocal(stream)}
                onChange={(e) => {
                  setStream(e.target.value)
                  if (isLocal(e.target.value)) onSettings({ stream: e.target.value })
                }}
              />
            </SettingsRow>
          )}
          {settings.source === "device" && <CardGain backend={backend} device={settings.device} className="flex items-center justify-between gap-2 max-[400px]:flex-col max-[400px]:items-start" />}
          <SettingsRow label="Decoder gain" hint="Applied after the level in the top bar is measured. When that says Too loud, turn down the radio or the sound card instead.">
            <input type="range" aria-label="Decoder gain" className="w-40" min={-GAIN_DB} max={GAIN_DB} value={settings.gainDb} onChange={(e) => onSettings({ gainDb: Number(e.target.value) })} />
            <span className="w-14 text-right font-mono text-xs">{settings.gainDb} dB</span>
          </SettingsRow>
          <Check on={hasOwnSound(settings)} onChange={(on) => onSettings(ownSound(settings, on))}>Use separate audio settings for {modeName}</Check>
          {(settings.radio || settings.secondDial) && <Check on={settings.secondDial} onChange={(secondDial) => onSettings({ secondDial })}>This audio comes from the radio's second receiver (VFO B)</Check>}
          {settings.secondDial && <p className="text-xs text-muted">Frequencies and tuning then use VFO B. Transmitting is off, because the radio transmits on its main VFO. The station has to be started with --second-vfo.</p>}
        </SettingsGroup>
        <SettingsGroup title="Transmit audio">
          <SettingsRow label="Audio output" hint="Choose the output connected to your radio, not your speakers.">
            <select
              aria-label="Transmit audio output" className={WIDE} value={settings.output ? (chosen === null ? "default" : `=${chosen}`) : ""}
              onChange={(e) => onSettings({ output: e.target.value === "default" ? { kind: "default" } : e.target.value ? { kind: "device", name: e.target.value.slice(1) } : null })}
            >
              <option value="">None, transmitting is off</option>
              <option value="default">System default</option>
              {chosen !== null && !outputs.some((o) => o.label === chosen) && <option value={`=${chosen}`}>{chosen} (not found)</option>}
              {outputs.map((o) => <option key={o.label} value={`=${o.label}`}>{o.label}</option>)}
            </select>
          </SettingsRow>
        </SettingsGroup>
        <SettingsGroup title="Recording">
          <SettingsRow label="Format">
            <select aria-label="Recording format" className={WIDE} value={settings.recordSmall ? "opus" : "wav"} onChange={(e) => onSettings({ recordSmall: e.target.value === "opus" })}>
              <option value="wav">WAV, full quality</option>
              <option value="opus">Opus, small files</option>
            </select>
          </SettingsRow>
          {pick("Stop recording after", "recordMin", RECORD_MIN, (m) => (m < 60 ? `${m} minutes` : m === 60 ? "1 hour" : `${m / 60} hours`))}
          <div className="flex flex-wrap items-center gap-2">
            <Check on={settings.pictureFolder !== null} onChange={(on) => (on ? void pickFolder() : onSettings({ pictureFolder: null }))}>Save received pictures and charts automatically</Check>
            {settings.pictureFolder !== null && <Button size="sm" variant="outline" className="min-w-0" title={settings.pictureFolder} onClick={() => void pickFolder()}><span className="truncate">{fileName(settings.pictureFolder)}…</span></Button>}
          </div>
        </SettingsGroup>
      </>}
      {tab === "decode" && (
        <SettingsGroup title="Decoding">
          <SettingsRow label="FT8 and FT4 decoder" hint="Deep finds weaker signals and needs a faster computer.">
            <select aria-label="FT8 and FT4 decoder" className={WIDE} value={settings.depth} onChange={(e) => onSettings({ depth: e.target.value as Depth })}>
              {DEPTHS.map((d) => <option key={d.id} value={d.id}>{d.name}</option>)}
            </select>
          </SettingsRow>
          <Check on={settings.reverse} onChange={(reverse) => onSettings({ reverse })}>Reverse the tones</Check>
          <p className="text-xs text-muted">For a signal received on the wrong sideband, in RTTY, QPSK, DominoEX, THOR, MFSK, Olivia, Contestia, MT63, NAVTEX and SITOR-B.</p>
          <Check on={settings.keepOpen} onChange={(keepOpen) => onSettings({ keepOpen })}>Keep listening when I close the window</Check>
          <p className="text-xs text-muted">Decoding and recording continue, and nothing is transmitted. Open FathomDigital again to return to this window. To quit, press Stop listening first.</p>
        </SettingsGroup>
      )}
      {tab === "waterfall" && <>
        <SettingsGroup title="Range">
          {pick("Lowest frequency", "lowHz", LOWS_HZ, (hz) => `${hz} Hz`)}
          {pick("Highest frequency", "topHz", topsOf(settings.mode), (hz) => `${hz} Hz`)}
          <Check on={settings.airScale} onChange={(airScale) => onSettings({ airScale })}>Show radio frequencies instead of audio frequencies</Check>
          <p className="text-xs text-muted">Needs the radio's frequency from the station.</p>
        </SettingsGroup>
        <SettingsGroup title="Look">
          <SettingsRow label="Palette">
            <select aria-label="Palette" className={WIDE} value={settings.palette} onChange={(e) => onSettings({ palette: e.target.value })}>
              {[...BUILT_IN_PALETTES, ...readUserPalettes(localStorage.getItem(PALETTES_KEY))].map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
            </select>
          </SettingsRow>
          {pick("Speed", "speed", SPEEDS, (s) => `${s}×`)}
          <SettingsRow label="Resolution">
            <select aria-label="Resolution" className={WIDE} value={settings.detail} onChange={(e) => onSettings({ detail: e.target.value as Detail })}>
              {DETAILS.map((d) => <option key={d.id} value={d.id}>{d.name}</option>)}
            </select>
          </SettingsRow>
          {pick("Floor", "floorDb", FLOORS_DB, (d) => (d === 0 ? "Default" : d < 0 ? `${-d} dB lower, shows more noise` : `${d} dB higher, hides more noise`), "The level shown as the darkest color.")}
          {pick("Contrast range", "spanDb", SPANS_DB, (d) => `${d} dB`, "From the darkest to the brightest color. Less gives more contrast.")}
          {pick("Time lines", "guideS", GUIDES_S, (s) => (s ? `Every ${s} seconds, UTC` : "Off"))}
          <Check on={settings.smooth} onChange={(smooth) => onSettings({ smooth })}>Smooth the waterfall</Check>
          <Check on={settings.dim} onChange={(dim) => onSettings({ dim })}>Darken everything beside the selected signal</Check>
        </SettingsGroup>
      </>}
      {tab === "display" && <>
        <DisplaySettings
          theme={isThemeName(settings.theme) ? settings.theme : "system"} onTheme={(theme) => onSettings({ theme })}
          units={settings.units} onUnits={(units) => onSettings({ units })} zoom={zoom}
        />
        <StationOffer ask={backend.stationIdentity} own={{ theme: isThemeName(settings.theme) ? settings.theme : "system", units: settings.units }} onUse={(take) => onSettings({ ...(take.theme && { theme: take.theme }), ...(take.units && { units: take.units }) })} />
        <SettingsGroup title="Panels">
          <ArrangePanels set={PANELS} all={space} onChange={onSpace} without="Without it, the waterfall stands beside the text." />
        </SettingsGroup>
      </>}
      {tab === "system" && <SettingsGroup title="Updates"><UpdatePanel {...backend.updates} /></SettingsGroup>}
    </SidePanel>
  )
}
