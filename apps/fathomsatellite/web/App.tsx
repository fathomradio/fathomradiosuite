import { buildStationList, MapView, nextIndex, parseLocator, projectionChoiceId, projectionChoices, ProjectionSwitch, WHOLE_MAP } from "@fathom/map"
import { applyTheme } from "@fathom/theme"
import { Button, distanceText, orbitSpeedText, RecordingList, StationOffer, type Units } from "@fathom/ui"
import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactNode } from "react"
import example from "../examples/iss-2008.tle?raw"
import { Help } from "./Help.tsx"
import { own, satelliteReport } from "./report.ts"
import { fromInput, plannedNow, searchFrom, SPEEDS, standing, toInput, withSpeed, type Planned } from "./clock.ts"
import { PointingCheck } from "./PointingCheck.tsx"
import { Arrange } from "./Arrange.tsx"
import { FollowBar, FollowPass, LogContact } from "./FollowPass.tsx"
import { Announcements } from "./Announcements.tsx"
import { aloud, events, isFirstWording, speak, unsaid, wording, type Said } from "./announce.ts"
import { calendar } from "./calendar.ts"
import {
  clock, compass, daylight, describePass, findPass, heardHz, MAX_SEARCHED, passKey, shadow, span, step, upcoming,
  type Pass, type Position,
} from "./passes.ts"
import { mapItems, times } from "./lines.ts"
import { candidates, incomplete } from "./reach.ts"
import { ReachList } from "./Reach.tsx"
import { SatelliteCard } from "./SatelliteCard.tsx"
import { Catalog, contents, FAR_DAYS, passesAhead, trackAt, openSources, planShared, openTransmitters, positionAt, search, type Found, type Observer } from "./search.ts"
import { choose, NO_PLAN, picked } from "./partners.ts"
import { HorizonChart } from "./HorizonChart.tsx"
import { rowName, type Look, type RowId } from "./layout.ts"
import { Partners } from "./Partners.tsx"
import { MAX_HZ, MAX_TRACKED, MIN_HZ, parseSettings, type Settings } from "./settings.ts"
import { Downloads, useRemote } from "./Downloads.tsx"
import { PushTo } from "./PushTo.tsx"
import { ask, feedName, forgetRecording, recordings, stationIdentity } from "./remote.ts"
import { Sources } from "./Sources.tsx"
import { Transmitters, WishList } from "./Transmitters.tsx"
import { bySatellite, firstChoice, fits, KINDS, middle } from "./transmitters.ts"
import { MAX_SOURCES, parseSources, pastedName, withSource, type Source, type SourceReport } from "./sources.ts"
import { SkyChart } from "./SkyChart.tsx"
import { ElevationChart, Timeline } from "./Timeline.tsx"

const SETTINGS = "fathomsatellite.settings"
const ELEMENTS = "fathomsatellite.elements"
/** The example elements are from 2008, so the example plans from then. */
const EXAMPLE = { name: "Example: ISS in 2008", text: example, from: 1222038000, grid: "FN31" }
/** The first view: about 5000 km around home, which holds a whole low pass. */
const AROUND_HOME = { ...WHOLE_MAP, zoom: 4 }
const FIELD = "h-9 rounded-md border border-line bg-abyss px-2 text-sm"

const stored = (key: string) => {
  try { return localStorage.getItem(key) } catch { return null }
}
const keep = (key: string, value: string) => {
  try { localStorage.setItem(key, value); return true } catch { return false }
}
const savedSources = () => parseSources(stored(ELEMENTS))
const NO_REPORTS: ReadonlyMap<string, SourceReport> = new Map()
const NO_NAMES: ReadonlyMap<string, string> = new Map()
const deviceNow = () => Math.floor(Date.now() / 1000)

/** Hours, minutes and seconds left. */
const countdown = (seconds: number) => {
  const s = Math.max(0, Math.round(seconds))
  return [Math.floor(s / 3600), Math.floor(s / 60) % 60, s % 60].map(n => String(n).padStart(2, "0")).join(":")
}
const age = (seconds: number) => {
  const days = Math.abs(seconds) / 86400
  return `${days.toFixed(1)} days ${seconds < 0 ? "ahead of this time" : "old"}`
}
const LOOK_STYLE: Record<Look, string> = { plain: "", large: "text-lg font-medium", amber: "text-lg font-medium text-amber", foam: "text-lg font-medium text-foam" }
const shift = (hz: number) => `${hz < 0 ? "−" : "+"}${(Math.abs(hz) / 1000).toFixed(2)} kHz`

const readings = (live: Position, units: Units): Record<RowId, string> => ({
  azimuth: `${live.azimuth.toFixed(1)}° ${compass(live.azimuth)}`,
  elevation: `${live.elevation.toFixed(1)}°${live.elevation < 0 ? ", below the horizon" : ""}`,
  range: `${distanceText(live.rangeKm, units)}, ${live.rangeRateKmS < 0 ? "approaching" : "receding"} at ${orbitSpeedText(Math.abs(live.rangeRateKmS), units)}`,
  ground: `${distanceText(live.groundKm, units)} to the point below it`,
  altitude: distanceText(live.altitudeKm, units),
  speed: `${orbitSpeedText(live.speedKmS, units)}, heading ${Math.round(live.heading)}° ${compass(live.heading)}`,
  sunlight: { full: "In sunlight", partial: "Partly shaded by the Earth", eclipse: "In the Earth's shadow" }[live.sunlight],
  sky: `${daylight(live.sunElevation)}, sun at ${live.sunElevation.toFixed(1)}°`,
  coverage: `${distanceText(live.footprintKm, units)} around the point below it`,
})

function Field({ label, children }: { label: string; children: ReactNode }) {
  return <label className="flex flex-col gap-1 text-xs text-muted">{label}{children}</label>
}

export function App() {
  const [showList, setShowList] = useState(false)
  const [settings, setSettings] = useState<Settings>(() => parseSettings(stored(SETTINGS)))
  const [sources, setSources] = useState<Source[]>(savedSources)
  const [message, setMessage] = useState("")
  const remote = useRemote()
  const [edit, setEdit] = useState<{ name: string; text: string } | null>(null)
  /** Raised when the page, not the operator, fills in the downlink. */
  const [filled, setFilled] = useState(0)
  /** A chosen planning time, or null to follow the device's clock. */
  const [planning, setPlanning] = useState(false)
  const planButton = useRef<HTMLButtonElement>(null)
  const [planned, setPlanned] = useState<Planned | null>(null)
  const [device, setDevice] = useState(deviceNow)
  const [exampleOn, setExampleOn] = useState(false)
  const [found, setFound] = useState<Found | null>(null)
  const [searched, setSearched] = useState(0)
  const [chosen, setPass] = useState<Pass | null>(null)
  /** A satellite the operator chose that has no pass in the list, or null. */
  const [alone, setAlone] = useState<number | null>(null)
  const [hovered, setHovered] = useState<number | null>(null)
  const [filter, setFilter] = useState("")
  const [projectionId, setProjectionId] = useState(projectionChoiceId({ kind: "azimuthal", home: { lat: 0, lon: 0 } }))
  const [view, setView] = useState(AROUND_HOME)
  const list = useRef<HTMLUListElement>(null)
  const spoken = useRef<Said[]>([])
  const [log, setLog] = useState<string[]>([])

  useEffect(() => {
    const timer = setInterval(() => setDevice(deviceNow()), 1000)
    return () => clearInterval(timer)
  }, [])

  useEffect(() => { applyTheme(settings.theme) }, [settings.theme])

  const set = (change: Partial<Settings>) => setSettings(old => {
    const next = { ...old, ...change }
    if (!exampleOn) keep(SETTINGS, JSON.stringify(next))
    return next
  })

  const now = planned ? plannedNow(planned, device) : device
  const local = settings.localTime
  const cell = parseLocator(settings.grid.trim())
  const home = cell?.center
  const projection = projectionChoices(home).find(c => c.id === projectionId)?.projection ?? { kind: "mercator" as const }
  // The example stands alone.
  const status = exampleOn ? null : remote.status
  const files = remote.files
  // The status changes with every look. What it is used for here does not.
  const uses = status?.feeds.map(f => `${f.id} ${f.on}`).join() ?? ""
  const known = useMemo(() => openTransmitters(status, files), [uses, files])
  const sent = useMemo(() => bySatellite(known), [known])
  const downloaded = status?.feeds.some(f => f.on && f.holds !== "transmitters" && files.has(f.id)) ?? false
  const catalog = useMemo(() => sources.length || downloaded ? openSources(sources, status, files, known) : null, [sources, downloaded, uses, files, known])
  const { satellites, problems, sources: reports } = useMemo(() => catalog ? contents(catalog) : { satellites: [], problems: [], sources: [] }, [catalog])
  const isAny = settings.wish.kind === "any" && !settings.wish.uplink && !settings.wish.receive.trim()
  const byName = useMemo(() => new Map(reports.map(r => [r.name, r])), [reports])
  const wanted = useMemo(() => {
    const favourites = new Set(settings.favourites)
    const chosen = settings.onlyFavourites ? satellites.filter(s => favourites.has(s.id)) : satellites
    return sent.size && !isAny ? chosen.filter(s => sent.get(s.id)?.some(t => fits(t, settings.wish))) : chosen
  }, [satellites, settings.favourites, settings.onlyFavourites, sent, settings.wish])

  // Search from two hours back, so a pass under way is seen from its rise,
  // and again every half hour.
  const slot = searchFrom(planned, device)
  const lat = home?.lat
  const lon = home?.lon
  useEffect(() => {
    setFound(null)
    setSearched(0)
    if (!catalog || lat === undefined || lon === undefined) return
    const at: Observer = [lat, lon, settings.heightM, settings.maskDeg]
    return search(catalog, wanted.slice(0, MAX_SEARCHED), at, slot - 7200, slot + settings.hours * 3600 + 3600, settings.twilight, setFound, setSearched)
  }, [catalog, wanted, lat, lon, settings.heightM, settings.maskDeg, settings.hours, settings.twilight, slot])

  const active = useMemo(() => settings.partners.filter(p => p.active), [settings.partners])
  const [plan, setPlan] = useState(NO_PLAN)
  useEffect(() => {
    setPlan(NO_PLAN)
    if (!catalog || !found || !active.length || lat === undefined || lon === undefined) return
    return planShared(catalog, found.passes, [lat, lon, settings.heightM, settings.maskDeg], active, settings.minShared * 60, setPlan)
  }, [catalog, found, active, settings.minShared])
  const sharedIn = (p: Pass) => plan.shared.get(passKey(p)) ?? []
  // A shared time that is over does not make a pass worth choosing.
  const isShared = (p: Pass) => sharedIn(p).some(w => w.end > now)
  const passes = useMemo(
    () => picked(upcoming(found?.passes ?? [], now, settings.minPeak, settings.hours), settings.pick, isShared)
      .filter(p => !settings.onlyByEye || p.byEye.some(([, to]) => to > now)),
    [found, now, settings.minPeak, settings.hours, settings.pick, settings.onlyByEye, plan],
  )
  const observer: Observer | null = home ? [home.lat, home.lon, settings.heightM, settings.maskDeg] : null
  // One without a pass in the list may still have one later, or one that the settings leave out.
  const lonely = useMemo(() => {
    const satellite = satellites.find(s => s.id === alone)
    if (!catalog || !observer || !satellite) return null
    return { satellite, passes: passesAhead(catalog, satellite.id, observer, slot - 7200, settings.twilight) }
  }, [catalog, satellites, alone, lat, lon, settings.heightM, settings.maskDeg, settings.twilight, slot])
  const listed = lonely && passes.find(p => p.satellite === lonely.satellite.id)
  const later = lonely?.passes.find(p => p.end > now)
  // The one from the search over all satellites is the one whose shared times are known.
  const selected = lonely ? listed ?? (later && (findPass(found?.passes ?? [], later) ?? later))
    : choose(passes, chosen, findPass(passes, chosen), settings.pick, settings.stay, isShared)
  const shownId = lonely?.satellite.id ?? selected?.satellite
  const shownName = lonely?.satellite.name ?? selected?.name ?? ""
  const setChosen = (p: Pass | null) => { setPass(p); setAlone(null) }
  const showSatellite = (id: number) => {
    const p = passes.find(p => p.satellite === id)
    if (p) setChosen(p)
    else setAlone(id)
  }
  const names = useMemo(() => new Map(satellites.map(s => [s.id, s.name])), [satellites])
  const positions = useMemo(() => {
    if (!catalog || !observer) return []
    const shown = new Map(passes.filter(p => p.start <= now).map(p => [p.satellite, p.name]))
    for (const id of settings.tracked) if (names.has(id)) shown.set(id, names.get(id)!)
    if (shownId !== undefined) shown.set(shownId, shownName)
    return [...shown].flatMap(([id, name]) => {
      const at = positionAt(catalog, id, observer, now)
      return at ? [{ id, name, at }] : []
    })
  }, [catalog, lat, lon, settings.heightM, settings.maskDeg, passes, shownId, shownName, settings.tracked, names, now])
  const live = positions.find(p => p.id === shownId)?.at ?? null
  // The shadow moves slowly, and its height is the selected satellite's.
  const shadowKm = settings.panels.shadow && live ? Math.round(live.altitudeKm / 10) * 10 : null
  const minute = Math.floor(now / 60)
  // The track is worked out once a minute, on whole minutes so the time marks are met.
  const track = useMemo(() => catalog && observer && shownId !== undefined
    ? trackAt(catalog, shownId, observer, times((minute - settings.trackBefore) * 60, (minute + settings.trackAfter) * 60, 60)) : [],
  [catalog, lat, lon, shownId, minute, settings.trackBefore, settings.trackAfter])
  const windows = useMemo(() => catalog && observer && selected
    ? sharedIn(selected).map(w => ({ with: w, track: trackAt(catalog, selected.satellite, observer, times(w.start, w.end, 15)) })) : [],
  [catalog, lat, lon, selected, plan])
  const circled = useMemo(() => new Set([shownId ?? -1, hovered ?? -1, ...settings.tracked]), [shownId, hovered, settings.tracked])
  const rows = useMemo(
    () => buildStationList([...mapItems({
      satellites: positions, circled, pass: selected, windows, partners: active, lines: settings.lines, now, local,
      // The line goes through the satellite itself, which is between two minutes.
      track: live ? [...track.filter(p => p.utc < now), { utc: now, lat: live.lat, lon: live.lon }, ...track.filter(p => p.utc > now)] : track,
    }), ...(shadowKm === null ? [] : [shadow(shadowKm, minute * 60, settings.units)])], { home, now: now * 1000 }),
    [selected, shownId, positions, circled, track, windows, active, settings.lines, local, lat, lon, now, shadowKm, minute, settings.units],
  )
  // What happens at a planning time is not happening.
  const current = planned === null ? events((found?.passes ?? []).filter(p => p.peakElevation >= settings.minPeak), now, settings.announce, local, sharedIn) : []
  const said = current.map(e => e.text).join(". ")
  useEffect(() => {
    const fresh = unsaid(current, spoken.current)
    if (!fresh.length) return
    spoken.current = [...spoken.current, ...fresh].slice(-1000)
    setLog(old => [...fresh.map(e => `${clock(now, local).slice(11)} ${e.text}`).reverse(), ...old].slice(0, 50))
    if (status?.push.site) for (const e of fresh) void remote.send({ do: "say", text: e.text, again: false })
    if (settings.announce.how === "speech") speak(aloud(fresh, settings.announce.speech.spelling), isFirstWording(settings.announce.words), settings.announce.speech)
  }, [said])
  const testAnnouncement = () => {
    if (!selected) return "There is no pass to test with."
    const { how, leadMin, speech, words } = settings.announce
    const text = `Test: ${wording(words.soon || words.rise || words.set, selected, "soon", leadMin, local)}`
    setLog(old => [`${clock(device, local).slice(11)} ${text}`, ...old].slice(0, 50))
    if (how !== "off" && status?.push.site) void remote.send({ do: "say", text, again: true })
    if (how === "speech") speak(text, isFirstWording(words), speech)
    return how === "off" ? "Announcements are off, so passes will not be announced." : text
  }

  const keepSources = (next: Source[]) => {
    setSources(next)
    return keep(ELEMENTS, JSON.stringify(next))
  }
  /** Add elements, or say why not. They join what was saved, never the example. */
  const add = (name: string, text: string, first = false): string => {
    const imported = deviceNow()
    if (contents(new Catalog(text, imported)).satellites.length === 0) return `${name} has no usable elements, so nothing changed.`
    const old = savedSources()
    if (old.length >= MAX_SOURCES && !old.some(s => s.name === name)) return `Remove a source first. ${MAX_SOURCES} is the most.`
    if (exampleOn) setSettings(parseSettings(stored(SETTINGS)))
    setExampleOn(false)
    setPlanned(null)
    setMessage(keepSources(withSource(exampleOn ? old : sources, { name, text, imported }, first)) ? "" : `${name} is too large to keep. Open it again next time.`)
    return ""
  }
  const open = async (file: File | undefined) => {
    if (!file) return
    const wrong = add(file.name, await file.text())
    if (wrong) setMessage(wrong)
  }
  const showExample = () => {
    setExampleOn(true)
    setSources(withSource([], { name: EXAMPLE.name, text: EXAMPLE.text, imported: EXAMPLE.from }))
    setPlanned(standing(EXAMPLE.from))
    setSettings(old => ({ ...old, grid: EXAMPLE.grid, onlyFavourites: false }))
    setMessage("")
  }
  const closeExample = () => {
    setExampleOn(false)
    setSources(savedSources())
    setPlanned(null)
    setSettings(parseSettings(stored(SETTINGS)))
  }
  const saveCalendar = () => {
    const text = calendar(passes, new Map(satellites.map(s => [s.id, s.epoch])), { leadMin: settings.remindMin, minPeak: settings.remindPeak }, now)
    const url = URL.createObjectURL(new Blob([text], { type: "text/calendar" }))
    const link = document.createElement("a")
    link.href = url
    link.download = `passes-${clock(now, false).slice(0, 10)}.ics`
    link.click()
    setTimeout(() => URL.revokeObjectURL(url), 10_000)
  }
  const epoch = satellites.find(s => s.id === shownId)?.epoch
  const offered = shownId === undefined ? [] : sent.get(shownId) ?? []
  // What the operator last listened to on this satellite, or else what the list offers for the radio.
  const kept = shownId === undefined ? undefined : settings.downlinks[shownId]
  const first = kept ? undefined : firstChoice(offered, settings.wish)?.downlink
  const downlink = kept ?? (first ? middle(first) : undefined)
  const reachable = useMemo(() => candidates(passes, now, sent, settings.wish), [passes, now, sent, settings.wish])
  const under = positions.find(p => p.id === hovered)
  const setDownlink = (id: number, mhz: string) => {
    const { [id]: _, ...rest } = settings.downlinks
    const hz = Math.round(Number(mhz) * 1e6)
    set({ downlinks: hz >= MIN_HZ && hz <= MAX_HZ ? { ...rest, [id]: hz } : rest })
  }
  const go = (by: 1 | -1) => {
    const to = step(wanted, shownId, by)
    if (to) showSatellite(to.id)
  }
  const onKey = (e: KeyboardEvent) => {
    const to = nextIndex(passes.findIndex(p => p === selected), e.key, passes.length)
    if (to === undefined) return
    e.preventDefault()
    setChosen(passes[to]!)
    list.current?.children[to]?.scrollIntoView({ block: "nearest" })
  }
  const matches = satellites
    .filter(s => `${s.name} ${s.id}`.toLowerCase().includes(filter.trim().toLowerCase()))
    .slice(0, 100)
  const toggle = (id: number) => set({
    favourites: settings.favourites.includes(id) ? settings.favourites.filter(f => f !== id) : [...settings.favourites, id],
  })
  const number = (key: "heightM" | "maskDeg" | "hours" | "minPeak" | "twilight" | "remindMin" | "remindPeak", low: number, high: number) => (
    <input type="number" className={`${FIELD} w-20`} min={low} max={high} value={settings[key]}
      onChange={e => {
        const v = e.target.valueAsNumber
        if (v >= low && v <= high) set({ [key]: v })
      }} />
  )

  // A section at the end of a column would otherwise open past the end of the window.
  const showOpened = (e: MouseEvent) => {
    const section = (e.target as Element).closest("summary")?.parentElement
    if (section) setTimeout(() => section.scrollIntoView({ block: "nearest" }))
  }

  return (
    <div className="flex h-dvh min-h-0 flex-col" onClick={showOpened}>
      <header className="flex flex-wrap items-end gap-2 border-b border-line bg-panel px-4 py-2">
        <h1 className="self-center text-base font-semibold">FathomSatellite</h1>
        <Field label="Orbital elements (TLE or OMM)">
          <input type="file" accept=".tle,.txt,.json,.csv,.3le" className="min-h-9 w-56 max-w-full text-sm file:mr-2 file:cursor-pointer file:rounded-md file:border file:border-line file:bg-abyss file:px-3 file:py-1"
            onChange={e => { void open(e.target.files?.[0]); e.target.value = "" }} />
        </Field>
        <Field label="Your grid">
          <input className={`${FIELD} w-24 font-mono`} value={settings.grid} maxLength={8} placeholder="FN31" spellCheck={false}
            aria-invalid={settings.grid !== "" && !cell} onChange={e => set({ grid: e.target.value })} />
        </Field>
        <Field label="Height, m">{number("heightM", -500, 10000)}</Field>
        {status && (
          <StationOffer
            // The header has no room to say that all is the same.
            className="self-center text-xs not-has-[button]:hidden" ask={stationIdentity} own={{ call: settings.call, grid: settings.grid, height_m: settings.heightM, units: settings.units, theme: settings.theme }}
            onUse={({ call, grid, height_m, units, theme }) => set({ ...(units && { units }), ...(theme && { theme }), ...(call && { call }), ...(grid && { grid }), ...(height_m != null && { heightM: height_m }) })}
          />
        )}
        <Field label="Horizon, °">{number("maskDeg", 0, 60)}</Field>
        <Field label="Forecast hours">{number("hours", 1, 72)}</Field>
        <Field label="Min. peak, °">{number("minPeak", 0, 90)}</Field>
        <label className="flex h-9 items-center gap-1 text-sm">
          <input type="checkbox" checked={local} onChange={e => set({ localTime: e.target.checked })} /> Local time
        </label>
        <div className="ml-auto text-right font-mono text-sm">
          <div>{clock(now, local)}</div>
          <div className={`font-sans text-xs ${planned ? "text-amber" : "text-muted"}`}>{planned ? `Planning time, ${SPEEDS.find(([s]) => s === planned.speed)?.[1].toLowerCase()}` : "Device time"}</div>
        </div>
        <button type="button" ref={planButton} aria-expanded={planning} aria-controls="planning"
          className="min-h-8 rounded-md border border-line px-3 text-sm font-medium hover:bg-wash aria-expanded:border-amber"
          onClick={() => setPlanning(!planning)}>Plan a time</button>
        <div id="planning" hidden={!planning} className="order-last w-full"
          onKeyDown={e => {
            if (e.key === "Escape" && !e.defaultPrevented) {
              setPlanning(false)
              planButton.current?.focus()
            }
          }}>
          <div className="flex flex-wrap items-end gap-3 border-t border-line pt-3 text-sm">
            <Field label="Date and time, UTC">
              <input key={planned ? `${planned.at} ${planned.speed}` : "now"} type="datetime-local" step={1} className={FIELD} defaultValue={toInput(now)}
                onBlur={e => { const to = fromInput(e.target.value); if (to !== null && to !== now) setPlanned({ at: to, since: device, speed: planned?.speed ?? 0 }) }} />
            </Field>
            <Field label="Playback speed">
              <select className={FIELD} value={planned?.speed ?? 0} onChange={e => setPlanned(withSpeed(planned ?? standing(now), Number(e.target.value), device))}>
                {SPEEDS.map(([speed, name]) => <option key={speed} value={speed}>{name}</option>)}
              </select>
            </Field>
            {planned && <Button size="sm" variant="outline" onClick={() => setPlanned(exampleOn ? standing(EXAMPLE.from) : null)}>{exampleOn ? "Reset example time" : "Use current time"}</Button>}
            <p className="max-w-sm text-xs text-muted">Planning mode pauses announcements, tracking and logging. Use orbital data close to the planned date.</p>
          </div>
        </div>
        {status && (
          <details className="text-sm" onToggle={e => setShowList(e.currentTarget.open)}>
            <summary className="font-medium">Recordings</summary>
            {showList && <div className="max-w-xl py-2"><RecordingList read={recordings} forget={forgetRecording} /></div>}
          </details>
        )}
        <Help known={own(settings)} folder={status && { path: status.folder, show: () => ask({ do: "showFolder" }) }} report={version => satelliteReport({
          version, settings, sources: sources.length, satellites: satellites.length, passes: found?.passes.length ?? null, example: exampleOn, lost: remote.lost, status: remote.status,
          problems: [message, ...problems, ...(found?.warnings ?? [])].filter(Boolean).slice(0, 20),
        }, Date.now(), navigator.userAgent)} />
      </header>

      <div role="status" className="px-4 text-sm">
        {said && <p className="py-2 font-medium text-amber">{said}</p>}
        {message && <p className="py-2">{message}</p>}
        {status && <FollowBar follow={status.follow} send={remote.send} />}
      </div>
      {exampleOn && (
        <p className="flex items-center gap-3 px-4 py-2 text-sm">
          Example only. Pass times use 2008 orbital data and a simulated station.
          <Button size="sm" variant="outline" className="shrink-0" onClick={closeExample}>Close example</Button>
        </p>
      )}

      {!catalog ? (
        <main className="mx-auto my-8 flex w-[calc(100%-2rem)] max-w-xl flex-col gap-3 rounded-xl border border-line bg-panel p-6 shadow-sm">
          <h2 className="text-lg font-semibold">{status ? "Load orbital data" : "Plan your first satellite pass"}</h2>
          <p>Enter your grid square and open a TLE or OMM file above. Refresh orbital data every few days for accurate pass times.</p>
          <p className="text-sm text-muted">Predictions run locally. Your location stays on this device. {status ? "Downloads start only on request." : ""}</p>
          <Downloads remote={remote} reports={NO_REPORTS} names={NO_NAMES} now={device} field={FIELD} open={status !== null} />
          <div><Button variant="outline" onClick={showExample}>Explore sample passes</Button></div>
        </main>
      ) : !home ? (
        <main className="p-6"><p>Enter your grid square above. Six characters, such as FN31aa, give better times than four.</p></main>
      ) : (
        <main className="grid min-h-0 flex-1 content-start gap-4 lg:content-stretch overflow-auto p-4 lg:grid-cols-[24rem_minmax(0,1fr)_18rem] lg:overflow-hidden">
          <section aria-label="Passes" className="flex min-w-0 flex-col gap-2 lg:min-h-0 lg:overflow-y-auto">
            <h2 className="font-medium">
              {found ? `${passes.length} ${passes.length === 1 ? "pass" : "passes"} in ${settings.hours} h`
                : `Searching ${Math.min(wanted.length, MAX_SEARCHED)} satellites, ${searched} done`}
            </h2>
            <p className="text-xs text-muted">{reports.map(r => r.name).join(", ") || "No source is on"}, {satellites.length} {satellites.length === 1 ? "satellite" : "satellites"}</p>
            {wanted.length > MAX_SEARCHED && (
              <p className="text-sm">Only the first {MAX_SEARCHED} of {wanted.length} satellites are searched. Mark your favourites to choose them.</p>
            )}
            {found && passes.length === 0 && (
              <p className="text-sm">{settings.onlyByEye ? "No pass can be seen by eye. Showing only those is set under Seen by eye." : settings.pick === "only" ? "No pass is shared with an active partner. Shared passes only is set under Partners." : !isAny && sent.size && wanted.length === 0 ? "No satellite offers what you chose under What it offers." : settings.onlyFavourites && wanted.length === 0 ? "None of your favourites are in these elements." : "No pass reaches the minimum peak. Lower it or search more hours."}</p>
            )}
            <ul ref={list} role="listbox" aria-label="Passes by start time" tabIndex={0} onKeyDown={onKey}
              aria-activedescendant={selected ? `pass-${passKey(selected)}` : undefined}
              className="max-h-72 overflow-y-auto lg:max-h-none lg:min-h-64 lg:flex-1 rounded-md border border-line">
              {passes.map(p => (
                <li key={passKey(p)} id={`pass-${passKey(p)}`} role="option" aria-selected={p === selected}
                  aria-label={`${describePass(p, now, local)}${isShared(p) ? `, shared with ${[...new Set(sharedIn(p).map(w => w.call))].join(" and ")}` : ""}`} onClick={() => setChosen(p)}
                  className="cursor-pointer border-b border-line px-3 py-2 text-sm aria-selected:bg-wash aria-selected:outline-1 aria-selected:-outline-offset-1 aria-selected:outline-amber">
                  <div className="flex justify-between gap-2">
                    <span className="truncate font-medium">{p.name}</span>
                    <span className={p.start <= now ? "font-medium text-foam" : ""}>{p.start <= now ? "Up now" : `in ${span(p.start - now)}`}</span>
                  </div>
                  <div className="flex justify-between gap-2 text-xs text-muted">
                    <span className="font-mono">{clock(p.start, local)}</span>
                    <span>{compass(p.startAzimuth)} to {compass(p.endAzimuth)}, {Math.round(p.peakElevation)}°, {span(p.end - p.start)}</span>
                  </div>
                  {p.byEye.length > 0 && <div className="text-xs text-muted">By eye from {clock(p.byEye[0]![0], local).slice(11)}</div>}
                  {isShared(p) && <div className="text-xs text-foam">Shared with {[...new Set(sharedIn(p).map(w => w.call))].join(", ")}</div>}
                </li>
              ))}
            </ul>
            <details className="max-h-64 shrink-0 overflow-y-auto text-sm">
              <summary>Favourites ({settings.favourites.length})</summary>
              <label className="flex items-center gap-1 py-1">
                <input type="checkbox" checked={settings.onlyFavourites} onChange={e => set({ onlyFavourites: e.target.checked })} /> Show favourites only
              </label>
              <input aria-label="Find a satellite by name or number" placeholder="Name or number" className={`${FIELD} w-full`} value={filter} onChange={e => setFilter(e.target.value)} />
              {matches.map(s => (
                <label key={s.id} className="flex items-center gap-2 py-1">
                  <input type="checkbox" checked={settings.favourites.includes(s.id)} onChange={() => toggle(s.id)} />
                  <span className="truncate">{s.name}</span>
                  <span className="ml-auto text-right text-xs text-muted">{[...new Set(sent.get(s.id)?.map(t => t.kind))].filter(k => k !== "other").map(k => KINDS[k].split(" ")[0]).join(", ")} {s.id}</span>
                </label>
              ))}
              {settings.favourites.length > 0 && <div className="py-1"><Button size="sm" variant="ghost" onClick={() => set({ favourites: [], onlyFavourites: false })}>Clear all favourites</Button></div>}
            </details>
            <details className="text-sm">
              <summary>What it offers{isAny || !sent.size ? "" : ` (${wanted.length} fit)`}</summary>
              <WishList wish={settings.wish} known={sent.size > 0} field={FIELD} onChange={wish => set({ wish })} />
            </details>
            {!exampleOn && (
              <Downloads remote={remote} reports={byName} names={new Map(status?.feeds.map(f => [f.id, feedName(f, sources)]))} now={device} field={FIELD} open={false} />
            )}
            {!exampleOn && (
              <Sources sources={sources} reports={byName} now={now} field={FIELD} edit={edit} onChange={next => { keepSources(next) }}
                onPaste={(name, text) => add(pastedName(sources, name), text, name === edit?.name)} />
            )}
            <ReachList list={reachable} why={incomplete(reachable, settings.wish)} tracked={settings.tracked} names={names} up={new Map(positions.map(p => [p.id, p.at]))} now={now} countdown={countdown}
              onSelect={showSatellite} onTrack={tracked => set({ tracked: tracked.slice(0, MAX_TRACKED) })} />
            <Partners settings={settings} field={FIELD} onChange={set} />
            <details className="text-sm">
              <summary>Seen by eye</summary>
              <div className="py-1"><Field label="Sun at least this far below the horizon, °">{number("twilight", 0, 18)}</Field></div>
              <label className="flex items-center gap-1 py-1">
                <input type="checkbox" checked={settings.onlyByEye} onChange={e => set({ onlyByEye: e.target.checked })} /> Show only passes that may be seen by eye
              </label>
              <p className="text-xs text-muted">The satellite is in sunlight while your sky is dark. Many satellites are too faint to see, and the weather is not known here. 6° is the end of civil twilight.</p>
            </details>
            <Announcements value={settings.announce} field={FIELD} log={log} push={status && <PushTo push={status.push} offline={status.offline} now={device} field={FIELD} send={remote.send} />} onChange={announce => set({ announce })} onTest={testAnnouncement} />
            <PointingCheck home={home} now={now} field={FIELD} />
            <Arrange settings={settings} field={FIELD} onChange={set} />
            <details className="text-sm">
              <summary>Calendar</summary>
              <div className="flex flex-wrap items-end gap-2 py-1">
                <Field label="Remind, min before">{number("remindMin", 0, 120)}</Field>
                <Field label="If the peak is over, °">{number("remindPeak", 0, 90)}</Field>
                <Button size="sm" variant="outline" disabled={!passes.some(p => p.start > now)} onClick={saveCalendar}>Save {passes.filter(p => p.start > now && !p.upAtStart).length} passes</Button>
              </div>
              <p className="text-xs text-muted">Saves the coming passes in this list as an .ics file. It does not hold your location.</p>
            </details>
            {[["Skipped records", problems], ["Warnings", found?.warnings ?? []]].map(([title, lines]) => (lines as string[]).length > 0 && (
              <details key={title as string} open={(lines as string[]).length <= 3} className="max-h-40 shrink-0 overflow-y-auto text-sm">
                <summary>{title} ({(lines as string[]).length})</summary>
                <ul>{(lines as string[]).slice(0, 100).map((l, i) => <li key={i}>{l}</li>)}</ul>
              </details>
            ))}
          </section>

          <section aria-label="Map" className="min-w-0 lg:min-h-0 lg:overflow-auto">
            {settings.panels.timeline && <Timeline passes={passes} selected={selected} now={now} hours={settings.hours} local={local} isShared={isShared} onSelect={setChosen} />}
            {settings.panels.map && <><div className="relative">
            {under && <SatelliteCard units={settings.units} name={under.name} at={under.at} list={sent.get(under.id) ?? []} />}
            <MapView className="mx-auto max-w-[78vh]" rows={rows} projection={projection} view={view} onViewChange={setView}
              utc={new Date(Math.floor(now / 60) * 60000)} home={home} selectedKey={rows.find(r => r.observation.sourceId === `now:${shownId}`)?.key} label="Satellite ground track and coverage"
              onSelect={row => {
                const id = /^now:(\d+)$/.exec(row.observation.sourceId)?.[1]
                if (id) showSatellite(Number(id))
              }}
              onHover={row => setHovered(Number(/^now:(\d+)$/.exec(row?.observation.sourceId ?? "")?.[1]) || null)} /></div>
            <ProjectionSwitch projection={projection} home={home} onChange={p => { setProjectionId(projectionChoiceId(p)); setView(p.kind === "azimuthal" ? AROUND_HOME : WHOLE_MAP) }} /></>}
            {!settings.panels.map && !settings.panels.timeline && <p className="text-sm text-muted">The map and the timeline are off. Turn them on under What to show.</p>}
          </section>

          <section aria-label="Selected pass" className="flex min-w-0 flex-col gap-3 lg:min-h-0 lg:overflow-y-auto">
            {shownId !== undefined ? (
              <>
                <div className="flex items-center justify-between gap-2">
                  <Button size="sm" variant="ghost" aria-label="Previous satellite" onClick={() => go(-1)}>‹</Button>
                  <h2 className="min-w-0 truncate font-medium">{shownName}</h2>
                  <Button size="sm" variant="ghost" aria-label="Next satellite" onClick={() => go(1)}>›</Button>
                </div>
                {!selected && <p className="text-sm">{found || lonely ? `It does not rise here in the next ${FAR_DAYS} days.` : ""}</p>}
                {lonely && selected && !listed && <p className="text-sm">This pass is not in the list. It is {selected.start > now + settings.hours * 3600 ? `more than ${settings.hours} hours away` : "left out by your settings"}.</p>}
                {selected && <>
                {settings.panels.sky && <SkyChart pass={selected} now={live} local={local} />}
                {settings.panels.horizon && <HorizonChart pass={selected} now={live} />}
                {settings.panels.elevation && <ElevationChart pass={selected} now={now} local={local} shared={sharedIn(selected)} />}
                <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-sm">
                  {([
                    [selected.upAtStart ? "Up since before" : "Rises", `${clock(selected.start, local)}, ${Math.round(selected.startAzimuth)}° ${compass(selected.startAzimuth)}`],
                    ["Peaks", `${clock(selected.peak, local)}, ${Math.round(selected.peakAzimuth)}° ${compass(selected.peakAzimuth)}, ${selected.peakElevation.toFixed(1)}° high`],
                    [selected.upAtEnd ? "Still up at" : "Sets", `${clock(selected.end, local)}, ${Math.round(selected.endAzimuth)}° ${compass(selected.endAzimuth)}`],
                    ["Length", span(selected.end - selected.start)],
                    ["By eye", selected.byEye.map(([a, b]) => `${clock(a, local).slice(11)} to ${clock(b, local).slice(11)}`).join(", ") || "not visible"],
                    [selected.start > now ? "Rises in" : "Sets in", countdown((selected.start > now ? selected.start : selected.end) - now)],
                  ]).map(([k, v]) => <div key={k} className="contents"><dt className="text-muted">{k}</dt><dd>{v}</dd></div>)}
                </dl></>}
                <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-sm">
                  {[
                    ...(downlink ? [["Listening to", `${(downlink / 1e6).toFixed(4)} MHz at the satellite${kept ? "" : ", from the published list"}`]] : []),
                    ...(epoch === undefined ? [] : [["Elements", `${age(now - epoch)}, ${satellites.find(s => s.id === shownId)?.source ?? ""}`]]),
                  ].map(([k, v]) => <div key={k} className="contents"><dt className="text-muted">{k}</dt><dd>{v}</dd></div>)}
                </dl>
                {catalog && !exampleOn && (
                  <div><Button size="sm" variant="ghost" onClick={() => {
                    // Edited elements are put first, or they would lose to the ones they came from.
                    setEdit({ name: `${shownName} edited`.slice(0, 60), text: catalog.record(shownId) })
                  }}>Edit its elements</Button></div>
                )}
                {selected && active.length > 0 && (
                  <>
                    <h3 className="text-sm font-medium">Partners</h3>
                    <ul className="text-sm">
                      {active.map(p => {
                        const windows = sharedIn(selected).filter(w => w.call === p.call)
                        return (
                          <li key={p.call}><span className="font-mono font-medium">{p.call}</span>{" "}
                            {windows.length ? windows.map(w => `${clock(w.start, local).slice(11)} to ${clock(w.end, local).slice(11)}, ${span(w.end - w.start)}, up to ${Math.round(w.partnerPeak)}° there`).join("; ")
                              : !findPass(found?.passes ?? [], selected) ? "not worked out this far ahead"
                              : plan.never.has(`${selected.satellite}:${p.call}`) ? "too far away for this satellite" : "not shared in this pass"}
                          </li>
                        )
                      })}
                    </ul>
                  </>
                )}
                {live && (
                  <>
                    <h3 className="text-sm font-medium">{planned === null ? "Now" : "At the planning time"}</h3>
                    <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-sm">
                      {settings.rows.filter(r => r.shown).map(({ id, look }) => (
                        <div key={id} className="contents"><dt className="text-muted">{rowName(id)}</dt><dd className={LOOK_STYLE[look]}>{readings(live, settings.units)[id]}</dd></div>
                      ))}
                    </dl>
                    <div className="flex flex-wrap items-end gap-3 text-sm">
                      <Field label="Downlink, MHz">
                        <input key={`${shownId} ${filled}`} type="number" step="any" className={`${FIELD} w-32 font-mono`} defaultValue={kept ? kept / 1e6 : ""}
                          onChange={e => setDownlink(shownId, e.target.value)} />
                      </Field>
                      {downlink && (
                        <p className="pb-1">Heard at <span className="font-mono">{(heardHz(downlink, live.rangeRateKmS) / 1e6).toFixed(6)}</span> MHz, {shift(heardHz(downlink, live.rangeRateKmS) - downlink)}</p>
                      )}
                    </div>
                  </>
                )}
                {offered.length > 0 && (
                  <Transmitters list={offered} rate={live?.rangeRateKmS} listening={downlink} credit={status?.feeds.find(f => f.holds === "transmitters")?.credit ?? ""}
                    onListen={hz => { setDownlink(shownId, String(hz / 1e6)); setFilled(n => n + 1) }} />
                )}
                {status && !planned && selected && catalog && observer && (
                  <FollowPass key={`follow ${passKey(selected)}`} pass={selected} follow={status.follow} elements={() => catalog.record(selected.satellite)} home={observer} downlink={downlink}
                    list={offered} clockS={settings.clockS} now={device} field={FIELD} onClock={clockS => set({ clockS })} send={remote.send} />
                )}
                {status && !planned && (
                  <LogContact key={`log ${shownId}`} id={shownId} name={shownName} call={settings.call} grid={settings.grid} downlink={downlink} list={offered} now={device} field={FIELD}
                    onCall={call => set({ call })} send={remote.send} />
                )}
                <p className="text-xs text-muted">{status ? "Predictions only. The radio and the antenna move only for a pass that you follow and allow at the station." : "Predictions only. Nothing here tunes a radio or turns an antenna."} Times are no better than this device's clock and the age of the elements.</p>
              </>
            ) : <p className="text-sm text-muted">No pass selected.</p>}
          </section>
        </main>
      )}
    </div>
  )
}
