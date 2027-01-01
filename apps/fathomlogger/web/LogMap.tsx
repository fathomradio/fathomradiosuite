import { CellCard, clampView, DisplayPanel, fitView, inspectCell, lunarLook, MapControls, MapView, parseLocator, placeAt, project, projectionChoiceId, ProjectionSwitch, saveView, StationList, SunCard, ReliefPanel, WHOLE_MAP, type StationRow } from "@fathom/map"
import { beaconMarks, BEACON_TURN_MS } from "@fathom/map/beacons"
import { Button } from "@fathom/ui"
import { distanceText } from "@fathom/ui/units"
import { useCallback, useContext, useEffect, useMemo, useState, type MouseEvent } from "react"
import type { Aurora, Radar, AwardSlots, Backend, ChanceMap, NearRow, Row, HeardWhere, QslSource, Sun, Usable } from "./api.ts"
import { activationNote } from "./activations.ts"
import { BANDS } from "./bandmap.ts"
import { placeMarks, RADII, readPlaces, savePlaces } from "./near.ts"
import { beaconText, readBeacons, saveBeacons } from "./beacons.ts"
import { UnitsContext } from "./units.ts"
import { spotKey, type SpotRow } from "./bus.ts"
import type { SortBy } from "./columns.ts"
import type { RosterRow } from "./rules.ts"
import { logMap } from "./map.ts"
import { readRelief, saveRelief, useBackdrop } from "./backdrop.ts"
import { boundsOf, readStreets, saveStreets } from "./streets.ts"
import { StreetSection } from "./StreetSection.tsx"
import { isInside } from "@fathom/map/places"
import { cellsOf, projectionFor, readDisplay, readProjection, readViews, saveDisplay, saveProjection, saveViews } from "./mapview.ts"
import { chanceMapText, chanceSquares, readChanceChoice, saveChanceChoice, STEPS, type ChanceChoice } from "./chancemap.ts"
import { loadCounties, readRegions, REGION_AWARDS, REGION_STATES, regionCounts, regionRows, regionTitle, saveRegions, type Counties, type RegionAward, type RegionChoice, type RegionState } from "./regions.ts"

import { giftRegions, giftsAt, giftText, inSeason, readGifts, saveGifts } from "./gifts.ts"
import { AGES, bandShown, filterText, GROUPS, passes, readFilter, saveFilter, withMode, youngEnough, type MapFilter } from "./mapfilter.ts"
import { spotAreas } from "./areas.ts"
import { heardHeat, heardMarks, heardText, HORIZONS, readHeard, saveHeard, type HeardChoice } from "./heardme.ts"
import { ageText, auroraLegend, auroraRegions, keepWeather, RADAR_EVERY_MS, radarLegend, radarNote, radarRegions, lastWeather, outlook, readSky, saveSky, SKY_EVERY_MS, skyFacts, STRENGTHS, SUN_VIEWS, USABLE_KINDS, usableLegend, usableNote, usableRegions, warning, type SkyChoice } from "./sky.ts"

type Props = {
  contacts: Row[]
  spots: RosterRow[]
  tuned: (spot: RosterRow) => boolean
  /** Where the radio is, when it is known. */
  radioBand: string | null
  /** `i` counts in `spots` as they came. */
  onMenu: (e: MouseEvent, i: number, cell: SortBy) => void
  home?: string | null
  /** The operator's call, to tell messages to this station from others. */
  own?: string | null
  onLookup: (call: string) => void
  sources: QslSource[]
  selectedSpot: string | null
  /** A spot to bring to the middle. A new `at` does it again. */
  center: { key: string; at: number } | null
  onSpot: (key: string | null) => void
  onDraft: (spot: SpotRow) => void
  onContact: (id: number) => void
  /** Each part of an award with its bands, from the whole log. */
  slots: (award: RegionAward, mode: RegionChoice["mode"]) => Promise<AwardSlots>
  /** The listed parks and summits around the operator. */
  nearPlaces: Backend["nearPlaces"]
  /** The grid of the GPS, or of the profile. */
  here: string
  /** The operator is at this one. */
  onAt: (reference: string) => void
  /** Asked only while its choice under Display is on. */
  sky: Pick<Backend, "chanceMap" | "spaceWeather" | "aurora" | "radar" | "usable" | "sun" | "heardWhere">
  /** Asked only while the street map is on. */
  streets: Pick<Backend, "streetTile" | "streets" | "keepStreets" | "completeStreets" | "stopStreets" | "forgetStreets">
  /** Nothing is asked while this is true. */
  offline: boolean
  report: (problem: string) => void
}

const layers = { worked: "Worked only", confirmed: "Confirmed", spots: "Spots", heardme: "Heard", beacons: "Beacons", places: "Listed parks and summits" }

const FIELD = "bg-transparent border border-line rounded px-1 py-0.5"

/** Needed has a color of its own, so that a state never worked stands out from the sea. */
const NEEDED = "#f97316"

/** Where the moon stands from home, with a warning when it cannot be used. */
function moonText(home: { lat: number; lon: number }, utc: Date): string {
  const look = lunarLook(home, utc)
  const at = `Moon from home: azimuth ${look.azimuth.toFixed(0)}°, elevation ${look.elevation.toFixed(1)}°`
  return look.belowHorizon ? `${at}, below the horizon` : look.low ? `${at}, low` : at
}

const intoView = (box: HTMLElement | null) => box?.scrollIntoView({ block: "nearest" })

export function LogMap({ contacts: allContacts, spots: allSpots, radioBand, home, own, onLookup, sources, tuned, onMenu, selectedSpot, center, onSpot, onDraft, onContact, slots, nearPlaces, here, onAt, sky, streets, offline, report }: Props) {
  const [hidden, setHidden] = useState(new Set<string>())
  const [contact, setContact] = useState<string | null>(null)
  const minute = Math.floor(Date.now() / 60000)
  const utc = useMemo(() => new Date(minute * 60000), [minute])
  const [filter, setFilter] = useState(readFilter)
  const band = bandShown(filter, radioBand)
  const { modes, days: age } = filter
  const contacts = useMemo(() => allContacts.filter((c) => passes(modes, band, c) && youngEnough(age, c, minute * 60_000)), [allContacts, modes, band, age, age ? minute : 0])
  const spots = useMemo(() => allSpots.filter((s) => passes(modes, band, s)), [allSpots, modes, band])
  const choose = (next: MapFilter) => {
    setFilter(next)
    saveFilter(next)
  }
  const policy = sources.join(",")
  const [heardOn, setHeardOn] = useState(readHeard)
  const [reports, setReports] = useState<{ call: string; all: HeardWhere[] }>({ call: "", all: [] })
  /** The station whose reports are shown: the operator's, or the selected spot's. */
  const heardCall = heardOn.other ? allSpots.find((s) => spotKey(s) === selectedSpot)?.call : own
  const whom = heardOn.other ? (heardCall ?? "") : "you"
  useEffect(() => {
    if (!heardOn.show || !heardCall) return
    let live = true
    sky.heardWhere(heardCall, heardOn.minutes).then((all) => live && setReports({ call: heardCall, all }), (e) => live && report(String(e)))
    return () => { live = false }
  }, [!heardOn.show, heardOn.minutes, heardCall, minute, sky])
  const heardBand = heardOn.band || band
  const heardMe = useMemo(() => (heardOn.show && reports.call === heardCall ? reports.all.filter((r) => passes(modes, heardBand, r)) : []), [heardOn.show, reports, heardCall, modes, heardBand])
  const [beaconsOn, setBeaconsOn] = useState(readBeacons)
  // From turn to turn, while they are shown.
  const [turn, setTurn] = useState(Date.now)
  useEffect(() => {
    if (!beaconsOn) return
    let timer: ReturnType<typeof setTimeout>
    const next = () => {
      setTurn(Date.now())
      timer = setTimeout(next, BEACON_TURN_MS - (Date.now() % BEACON_TURN_MS))
    }
    next()
    return () => clearTimeout(timer)
  }, [beaconsOn])
  // They send in CW only.
  const cwShown = passes(modes, "", { band: null, mode: "CW" })
  const beacons = useMemo(() => (beaconsOn && cwShown ? beaconMarks(turn, band) : []), [beaconsOn, turn, band, cwShown])
  const [placesKm, setPlacesKm] = useState(readPlaces)
  const [places, setPlaces] = useState<NearRow[]>([])
  useEffect(() => {
    if (!placesKm || !here) return setPlaces([])
    let live = true
    nearPlaces(here, placesKm).then((v) => live && setPlaces(v.rows), (e) => live && report(String(e)))
    return () => { live = false }
    // The history of each changes with the log.
  }, [placesKm, here, allContacts, nearPlaces])
  const marks = useMemo(() => [...placeMarks(places, minute * 60_000), ...(heardOn.show === "stations" ? heardMarks(heardMe) : []), ...beacons], [heardOn.show, heardMe, beacons, places])
  const heat = useMemo(() => (heardOn.show === "heat" ? heardHeat(heardMe, whom) : []), [heardOn.show, heardMe, whom])
  const [chanceOn, setChanceOn] = useState(readChanceChoice)
  const [chance, setChance] = useState<ChanceMap | null>(null)
  const hour = Math.floor(minute / 60)
  useEffect(() => {
    if (!chanceOn.on) return setChance(null)
    let live = true
    sky.chanceMap(chanceOn.season).then((found) => live && setChance(found), (e) => live && report(String(e)))
    return () => { live = false }
    // The counts change with the log and the hour.
  }, [chanceOn, hour, allContacts, sky])
  const chances = useMemo(() => chanceSquares(chance, band), [chance, band])
  const chooseChance = (part: Partial<ChanceChoice>) => {
    const next = { ...chanceOn, ...part }
    setChanceOn(next)
    saveChanceChoice(next)
  }
  const chooseHeard = (part: Partial<HeardChoice>) => {
    const next = { ...heardOn, ...part }
    setHeardOn(next)
    saveHeard(next)
  }
  const data = useMemo(() => logMap(contacts, spots, sources, home, Date.now(), own, (s) => tuned(s as RosterRow), marks), [contacts, spots, policy, home, own, minute, tuned, marks])
  // Only spots of one entity are joined. A log contact has its grid cell.
  const entities = useMemo(() => new Map(spots.map((s) => [spotKey(s), s.entity ?? undefined])), [spots])
  const entityOf = useCallback(({ observation: o }: StationRow) => (o.layer === "spots" ? entities.get(o.sourceId) : undefined), [entities])
  /** The stations of a number on the map, and which of them are still there. */
  const [group, setGroup] = useState<string[]>([])
  const members = group.flatMap((key) => data.rows.find((r) => r.key === key) ?? [])
  const rows = data.rows.filter(row => !hidden.has(row.observation.layer))
  const selected = rows.find(({ observation: o }) => (contact ? o.layer !== "spots" && o.sourceId === contact : o.layer === "spots" && o.sourceId === selectedSpot))
  const spot = selected?.observation.layer === "spots" ? spots.find(s => spotKey(s) === selectedSpot) : undefined
  /** Only the contacts on the map are known here. The search has them all. */
  const inLog = (call: string) => {
    const known = allContacts.filter((c) => c.call === call)
    return known.some((c) => c.confirmations?.some((s) => sources.includes(s))) ? "Confirmed" : known.length ? "In your log" : ""
  }
  const areas = useMemo(() => spotAreas(spot, !!selected && selected.location.kind !== "unknown"), [spot, selected?.location.kind])
  const [view, setView] = useState(WHOLE_MAP)
  const [display, setDisplay] = useState(readDisplay)
  const [chosen, setChosen] = useState(readProjection)
  const [views, setViews] = useState(readViews)
  const [panel, setPanel] = useState(false)
  /** The controls lie over the map and let it show through. */
  const [overMap, setOverMap] = useState(false)
  const [cell, setCell] = useState<string | null>(null)
  /** Under the mouse. A chosen grid comes first. */
  const [over, setOver] = useState<string>()
  /** Cards kept beside the map while others are looked at. */
  const [kept, setKept] = useState<string[]>([])
  const [regions, setRegions] = useState(readRegions)
  const [list, setList] = useState<AwardSlots | null>(null)
  // Where the award names no band or mode, it goes by the map. It is counted for one mode or for all.
  const awardBand = regions.band || band
  const awardMode = regions.mode || (modes.length === 1 ? modes[0]! : "")
  useEffect(() => {
    if (!regions.award) return setList(null)
    let live = true
    slots(regions.award, awardMode).then((l) => live && setList(l), (e) => live && report(String(e)))
    return () => { live = false }
    // Counted again when the log changes.
  }, [regions.award, awardMode, allContacts])
  const [counties, setCounties] = useState<Counties | null>(null)
  useEffect(() => {
    if (regions.award !== "counties" || counties) return
    let live = true
    loadCounties().then((c) => live && setCounties(c), (e) => live && report(String(e)))
    return () => { live = false }
  }, [regions.award, counties])
  const [giftsOn, setGiftsOn] = useState(readGifts)
  const season = inSeason(minute * 60_000)
  // Every ten seconds, while it is shown.
  const [tick, setTick] = useState(Date.now)
  useEffect(() => {
    if (!giftsOn || !season) return
    setTick(Date.now())
    const every = setInterval(() => setTick(Date.now()), 10_000)
    return () => clearInterval(every)
  }, [giftsOn, season])
  const gifts = useMemo(() => (giftsOn && season ? giftsAt(tick) : null), [giftsOn, season, tick])
  const sleigh = useMemo(() => (gifts ? giftRegions(gifts) : []), [gifts])
  const [skyOn, setSkyOn] = useState(readSky)
  const [weather, setWeather] = useState(lastWeather)
  const [aurora, setAurora] = useState<Aurora | null>(null)
  const [skyProblem, setSkyProblem] = useState({ weather: "", aurora: "", radar: "", usable: "", sun: "" })
  const [radar, setRadar] = useState<Radar | null>(null)
  const [usable, setUsable] = useState<Usable | null>(null)
  const [sun, setSun] = useState<Sun | null>(null)
  const [sunBig, setSunBig] = useState(false)
  useEffect(() => {
    if (offline || (!skyOn.weather && !skyOn.aurora && !skyOn.usable && !skyOn.sun)) return
    let live = true
    const ask = <T,>(part: "weather" | "aurora" | "usable" | "sun", of: () => Promise<T>, take: (got: T) => void) => {
      if (!skyOn[part]) return
      const said = (text: string) => live && setSkyProblem((p) => ({ ...p, [part]: text }))
      of().then((got) => { if (live) { take(got); said("") } }, (e) => said(String(e)))
    }
    const both = () => {
      ask("weather", sky.spaceWeather, (w) => { setWeather(w); keepWeather(w) })
      ask("aurora", sky.aurora, setAurora)
      ask("usable", sky.usable, setUsable)
      ask("sun", () => sky.sun(skyOn.sunView), setSun)
    }
    both()
    const every = setInterval(both, SKY_EVERY_MS)
    return () => { live = false; clearInterval(every) }
    // The strength is no reason to ask.
  }, [skyOn.weather, skyOn.aurora, !skyOn.usable, skyOn.sun, skyOn.sunView, sky, offline])
  useEffect(() => {
    if (offline || !skyOn.radar) return
    let live = true
    const said = (text: string) => live && setSkyProblem((p) => ({ ...p, radar: text }))
    const ask = () => void sky.radar().then((got) => { if (live) { setRadar(got); said("") } }, (e) => said(String(e)))
    ask()
    const every = setInterval(ask, RADAR_EVERY_MS)
    return () => { live = false; clearInterval(every) }
  }, [skyOn.radar, sky, offline])
  const chooseSky = (part: Partial<SkyChoice>) => {
    const next = { ...skyOn, ...part }
    setSkyOn(next)
    saveSky(next)
  }
  const lights = useMemo(() => auroraRegions(skyOn.aurora ? aurora : null, minute * 60_000, skyOn.strength), [skyOn.aurora, skyOn.strength, aurora, minute])
  const rain = useMemo(() => radarRegions(skyOn.radar ? radar : null, minute * 60_000), [skyOn.radar, radar, minute])
  const reach = useMemo(() => usableRegions(usable, skyOn.usable, minute * 60_000), [skyOn.usable, usable, minute])
  const usableAge = usable && skyOn.usable && usableNote(usable, skyOn.usable, minute * 60_000)
  const radarAge = radar && radarNote(radar, minute * 60_000)
  const colored = useMemo(() => regionRows({ ...regions, band: awardBand, mode: awardMode }, list, counties), [regions, awardBand, awardMode, list, counties])
  const regionColor: Record<RegionState, string> = { needed: NEEDED, worked: display.cells.colors.worked, confirmed: display.cells.colors.confirmed }
  const painted = useMemo(() => colored.filter((r) => r.region.rings.length).map((r) => ({ region: r.region, title: regionTitle(r), color: regionColor[r.state], opacity: 0.3 })), [colored, display])
  // The award is over the aurora, so that its names stay in reach.
  const drawn = useMemo(() => [...reach, ...lights, ...rain, ...chances, ...painted, ...heat, ...sleigh], [reach, lights, rain, chances, painted, heat, sleigh])
  const chooseRegions = (part: Partial<RegionChoice>) => {
    const next = { ...regions, ...part }
    // The list of another award is not this one's.
    if (part.award !== undefined || part.mode !== undefined) setList(null)
    setRegions(next)
    saveRegions(next)
  }
  const counts = regionCounts(colored)
  const unseen = colored.length - painted.length
  const [days, setDays] = useState(1)
  const projection = useMemo(() => projectionFor(chosen, data.home), [chosen, data.home?.lat, data.home?.lon])
  const [street, setStreet] = useState(readStreets)
  const [relief, setRelief] = useState(readRelief)
  const { backdrop, says: backdropSays } = useBackdrop({ street, relief, projection, view, home: data.home, now: utc, backend: streets, offline })
  const chooseRelief = (next: typeof relief) => {
    setRelief(next)
    saveRelief(next)
  }
  const inPlace = heardOn.show === "heat" && heardOn.alone
  const cells = useMemo(() => (inPlace ? [] : cellsOf(rows, display, data.home, Date.now())), [data, hidden, display, inPlace])
  // The card names the stations of a grid also while no grids are colored.
  const contents = useMemo(() => (cell || over || kept.length ? cellsOf(rows, { ...display, cells: { ...display.cells, on: true } }, data.home, Date.now()) : []), [data, hidden, display, !cell && !over && !kept.length])
  const look = (locator: string) => inspectCell(locator, contents, { home: data.home, precision: display.cells.precision })
  const inspected = cell ? look(cell) : undefined
  const hovered = !cell && over ? look(over) : undefined
  /** Spots that are on the map, and where. */
  const calling = rows.filter((r) => r.observation.layer === "spots").flatMap((r) => (r.location.kind === "unknown" ? [] : [r.location.position]))
  const middleOf = cell ? parseLocator(cell)?.center : undefined
  const keepViews = (next: typeof views) => {
    setViews(next)
    saveViews(next)
  }
  const showView = (v: (typeof views)[number]) => {
    if (!v) return
    const id = projectionChoiceId(v.projection)
    setChosen(id)
    saveProjection(id)
    setView(v.view)
  }
  const middle = (row: StationRow) => {
    const at = row.location.kind === "unknown" ? undefined : project(projection, row.location.position)
    // Never zoom out, so a view the operator chose stays as close.
    if (at) setView((now) => clampView({ center: at, zoom: Math.max(now.zoom, 4) }))
  }
  const [opened] = useState(Date.now)
  const mapUnit = useContext(UnitsContext) === "imperial" ? "mi" : "km"
  useEffect(() => {
    // One from before the map was opened is over.
    const row = center && center.at >= opened && data.rows.find(({ observation: o }) => o.layer === "spots" && o.sourceId === center.key)
    if (row) middle(row)
    // Only a new request moves the map, not each new spot.
  }, [center])
  const select = ({ observation: o }: StationRow) => {
    setContact(o.layer === "spots" ? null : o.sourceId)
    // The stations that heard a spot are shown as long as it is selected.
    if (o.layer !== "heardme" || !heardOn.other) onSpot(o.layer === "spots" ? o.sourceId : null)
  }
  const layerKeys = Object.entries(layers).filter(([id]) => (id !== "heardme" || heardOn.show === "stations") && (id !== "beacons" || beaconsOn) && (id !== "places" || placesKm > 0)).map(([id, name]) => ({
    id,
    name,
    toggle: () => setHidden((old) => {
      const next = new Set(old)
      if (!next.delete(id)) next.add(id)
      return next
    }),
  }))
  const controls = (
    <>
      <ProjectionSwitch projection={projection} home={data.home} onChange={(p) => {
        const id = projectionChoiceId(p)
        setChosen(id)
        saveProjection(id)
        setView(WHOLE_MAP)
      }} />
      <DisplayPanel distanceUnit={mapUnit} display={display} home={!!data.home} layers={layers} onChange={(d) => {
        setDisplay(d)
        saveDisplay(d)
      }} />
      <fieldset className="flex flex-col gap-1 text-sm">
        <legend className="font-semibold">Color by award</legend>
        <div className="flex flex-wrap gap-2">
          <select aria-label="Award to color" className={FIELD} value={regions.award} onChange={(e) => chooseRegions({ award: e.target.value as RegionChoice["award"] })}>
            <option value="">Nothing</option>
            {(Object.keys(REGION_AWARDS) as RegionAward[]).map((a) => <option key={a} value={a}>{REGION_AWARDS[a]}</option>)}
          </select>
          {regions.award && (
            <>
              <select aria-label="Band of the award" className={FIELD} value={regions.band} onChange={(e) => chooseRegions({ band: e.target.value })}>
                <option value="">Bands as the map</option>
                {Object.keys(BANDS).map((b) => <option key={b}>{b}</option>)}
              </select>
              <select aria-label="Mode of the award" className={FIELD} value={regions.mode} onChange={(e) => chooseRegions({ mode: e.target.value as RegionChoice["mode"] })}>
                <option value="">Modes as the map</option>
                {["CW", "Phone", "Digital"].map((m) => <option key={m}>{m}</option>)}
              </select>
            </>
          )}
        </div>
      </fieldset>
      <fieldset className="flex flex-col gap-1 text-sm">
        <legend className="font-semibold">Background, on this computer</legend>
        <label className="flex items-center gap-2"><input type="checkbox" checked={relief.on} onChange={(e) => chooseRelief({ ...relief, on: e.target.checked })} />Show relief, or the Earth from space</label>
        {relief.on && <ReliefPanel className="pl-6" choice={relief} home={!!data.home} onChange={chooseRelief} />}
        {relief.on && street.on && <p className="text-xs text-muted">The street map lies over it.</p>}
      </fieldset>
      <StreetSection backend={streets} choice={street} home={!!data.home} offline={offline} bounds={boundsOf(projection, view)} onChange={(next) => {
        setStreet(next)
        saveStreets(next)
      }} />
      <fieldset className="flex flex-col gap-1 text-sm">
        <legend className="font-semibold">From NOAA, over the internet</legend>
        <label className="flex items-center gap-2"><input type="checkbox" checked={skyOn.weather} onChange={(e) => chooseSky({ weather: e.target.checked })} />Space weather</label>
        <label className="flex items-center gap-2"><input type="checkbox" checked={skyOn.aurora} onChange={(e) => chooseSky({ aurora: e.target.checked })} />Aurora</label>
        {skyOn.aurora && (
          <label className="flex items-center gap-2 pl-6">Strength
            <input type="range" {...STRENGTHS} value={skyOn.strength} onChange={(e) => chooseSky({ strength: Number(e.target.value) })} />
          </label>
        )}
        <label className="flex items-center gap-2"><input type="checkbox" checked={skyOn.radar} onChange={(e) => chooseSky({ radar: e.target.checked })} />US weather radar</label>
        <label className="flex items-center gap-2">Highest usable frequency
          <select className={FIELD} value={skyOn.usable} onChange={(e) => chooseSky({ usable: e.target.value as SkyChoice["usable"] })}>
            {USABLE_KINDS.map(([kind, name]) => <option key={kind} value={kind}>{name}</option>)}
          </select>
        </label>
        <label className="flex items-center gap-2"><input type="checkbox" checked={skyOn.sun} onChange={(e) => chooseSky({ sun: e.target.checked })} />Picture of the sun</label>
        {skyOn.sun && (
          <label className="flex items-center gap-2 pl-6">Wavelength
            <select className={FIELD} value={skyOn.sunView} onChange={(e) => chooseSky({ sunView: e.target.value })}>
              {SUN_VIEWS.map((v) => <option key={v} value={v}>{Number(v)} Å</option>)}
            </select>
          </label>
        )}
        <p className="text-xs text-muted">Asked every 30 minutes while the map is open, the radar every 10. Nothing about you is sent.</p>
      </fieldset>
      <fieldset className="flex flex-col gap-1 text-sm">
        <legend className="font-semibold">Who heard a station</legend>
        <div className="flex flex-wrap gap-2">
          <select aria-label="Show reports as" className={FIELD} value={heardOn.show} onChange={(e) => chooseHeard({ show: e.target.value as HeardChoice["show"] })}>
            <option value="">Off</option>
            <option value="stations">Stations</option>
            <option value="heat">Heat map</option>
          </select>
          {heardOn.show && (
            <>
              <select aria-label="Stations they heard" className={FIELD} value={heardOn.other ? "other" : "you"} onChange={(e) => chooseHeard({ other: e.target.value === "other" })}>
                <option value="you">You</option>
                <option value="other">The selected spot</option>
              </select>
              <select aria-label="How far back" className={FIELD} value={heardOn.minutes} onChange={(e) => chooseHeard({ minutes: Number(e.target.value) })}>
                {Object.entries(HORIZONS).map(([m, name]) => <option key={m} value={m}>{name}</option>)}
              </select>
              <select aria-label="Band heard on" className={FIELD} value={heardOn.band} onChange={(e) => chooseHeard({ band: e.target.value })}>
                <option value="">Bands as the map</option>
                {Object.keys(BANDS).map((b) => <option key={b}>{b}</option>)}
              </select>
            </>
          )}
        </div>
        {heardOn.show === "heat" && <label className="flex items-center gap-2"><input type="checkbox" checked={heardOn.alone} onChange={(e) => chooseHeard({ alone: e.target.checked })} />In place of the grid cells</label>}
        <p className="text-xs text-muted">From the reports of PSK Reporter that are kept here. Activity asks for new ones.</p>
      </fieldset>
      <fieldset className="flex flex-col gap-1 text-sm">
        <legend className="font-semibold">From your log</legend>
        <label className="flex items-center gap-2"><input type="checkbox" checked={chanceOn.on} onChange={(e) => chooseChance({ on: e.target.checked })} />How often you worked each part at this hour</label>
        {chanceOn.on && <label className="flex items-center gap-2 pl-6"><input type="checkbox" checked={chanceOn.season} onChange={(e) => chooseChance({ season: e.target.checked })} />Only this time of the year</label>}
      </fieldset>
      <label className="flex items-center gap-2 text-sm"><input type="checkbox" checked={beaconsOn} onChange={(e) => {
        setBeaconsOn(e.target.checked)
        saveBeacons(e.target.checked)
      }} />NCDXF/IARU beacons</label>
      <label className="flex items-center gap-2 text-sm">Listed parks and summits
        <select className={FIELD} value={placesKm} onChange={(e) => {
          setPlacesKm(Number(e.target.value))
          savePlaces(Number(e.target.value))
        }}>
          <option value={0}>Off</option>
          {RADII.map((r) => <option key={r} value={r}>{distanceText(r, mapUnit === "mi" ? "imperial" : "metric")} from you</option>)}
        </select>
      </label>
      {season && (
        <label className="flex items-center gap-2 text-sm"><input type="checkbox" checked={giftsOn} onChange={(e) => {
          setGiftsOn(e.target.checked)
          saveGifts(e.target.checked)
        }} />Gift route of 24 December</label>
      )}
      <fieldset className="flex flex-col gap-1 text-sm">
        <legend className="font-semibold">Saved views</legend>
        {views.map((v, i) => (
          <div key={i} className="flex items-center gap-1">
            <input aria-label={`Name of view ${i + 1}`} className={`${FIELD} w-24 min-w-0 flex-1`} placeholder={`View ${i + 1}`} defaultValue={v?.name ?? ""} key={v?.name ?? ""}
              onBlur={(e) => { if (v && e.target.value.trim() !== v.name) keepViews(saveView(views, i, { ...v, name: e.target.value })) }} />
            <Button size="sm" variant="ghost" disabled={!v} title={`Alt+${i + 1} on the map`} onClick={() => showView(v)}>Show</Button>
            <Button size="sm" variant="ghost" onClick={() => keepViews(saveView(views, i, { name: v?.name ?? "", projection, view }))}>{v ? "Replace" : "Save this view"}</Button>
          </div>
        ))}
      </fieldset>
    </>
  )
  return (
    <section data-log-map aria-label="Offline log map" onKeyDownCapture={(e) => {
      const at = e.altKey && !e.ctrlKey && !e.metaKey ? /^Digit([1-9])$/.exec(e.code) : null
      if (!at || Number(at[1]) > views.length) return
      // Not a layer, which has the same digit without Alt.
      e.preventDefault()
      e.stopPropagation()
      showView(views[Number(at[1]) - 1])
    }} className="@container flex min-h-0 min-w-0 flex-1 flex-col gap-2 overflow-auto p-3">
      <div className="flex flex-wrap items-center gap-4 text-sm">
        <h2 className="font-medium">Offline map</h2>
        {layerKeys.map(({ id, name, toggle }, n) => (
          <label key={id} className="flex items-center gap-1">
            <input type="checkbox" checked={!hidden.has(id)} onChange={toggle} />
            <span aria-hidden title={`Key ${n + 1} on the map`} className="text-xs text-muted">{n + 1}</span>
            {name} ({data.rows.filter(row => row.observation.layer === id).length})
          </label>
        ))}
        <span role="group" aria-label="Shown on the map" className="flex flex-wrap items-center gap-2">
          <select aria-label="Band on the map" className={FIELD} value={filter.band} onChange={(e) => choose({ ...filter, band: e.target.value })}>
            <option value="">All bands</option>
            <option value="radio">The radio's band</option>
            {Object.keys(BANDS).map((b) => <option key={b}>{b}</option>)}
          </select>
          {GROUPS.map((g) => <Button key={g} size="sm" variant={filter.modes.includes(g) ? "outline" : "ghost"} aria-pressed={filter.modes.includes(g)} onClick={() => choose(withMode(filter, g))}>{g}</Button>)}
          <select aria-label="Age of contacts" className={FIELD} value={filter.days} onChange={(e) => choose({ ...filter, days: Number(e.target.value) })}>
            {Object.entries(AGES).map(([d, name]) => <option key={d} value={d}>{name}</option>)}
          </select>
          {filterText(filter, radioBand) && <span className="text-xs text-amber">{filterText(filter, radioBand)}</span>}
        </span>
        <Button size="sm" variant="ghost" aria-expanded={panel} onClick={() => setPanel(!panel)}>{panel ? "▾ Map options" : "▸ Map options"}</Button>
        <span className="text-xs text-muted">Current log results (up to 200) and filtered spots · {data.home ? `Home ${home}` : "Set a profile grid for range and bearing"}</span>
      </div>
      <div className="grid gap-4 @5xl:min-h-0 @5xl:flex-1 @5xl:grid-cols-[minmax(0,1fr)_32rem]">
        {/* Beside the list the map fits the height there is. Above it, it scrolls with the page. */}
        <div className="relative @5xl:min-h-60 @5xl:overflow-auto @5xl:[container-type:size]">
          {/* Over the map, so that nothing moves as the mouse does. */}
          {hovered && <div className="pointer-events-none absolute left-2 top-2 z-10 max-h-44 max-w-72 overflow-hidden rounded border border-line bg-panel p-2 opacity-95" aria-hidden><CellCard inspection={hovered} now={utc} /></div>}
          {panel && overMap && <MapControls onClose={() => setOverMap(false)}>{controls}</MapControls>}
          <MapView layers={layerKeys} className="mx-auto max-w-[max(14rem,min(60vh,100cqh-1.5rem))]" rows={rows} projection={projection} view={view} onViewChange={setView} utc={utc} home={data.home} display={display} backdrop={backdrop} regions={drawn} areas={areas} cells={cells} cellPrecision={display.cells.precision} onInspectCell={setCell} onHoverCell={setOver} selectedKey={selected?.key} onSelect={select} groupBy={entityOf} onGroup={(rows) => setGroup(rows.map((r) => r.key))} />
          {backdropSays && <p role="status" className="text-center text-xs text-amber">{backdropSays}</p>}
          {regions.award && list && (
            <p className="flex flex-wrap justify-center gap-x-3 text-xs tabular-nums">
              <span className="text-muted">{[REGION_AWARDS[regions.award], awardBand, awardMode].filter(Boolean).join(", ")}:</span>
              {(Object.keys(REGION_STATES) as RegionState[]).map((state) => (
                <span key={state} className="flex items-center gap-1"><span aria-hidden className="inline-block size-2.5 rounded-sm" style={{ background: regionColor[state] }} />{REGION_STATES[state]} {counts[state]}</span>
              ))}
              {unseen > 0 && <span className="text-muted">{unseen} without an outline here</span>}
            </p>
          )}
          {areas.length > 0 && (
            <p className="flex flex-wrap justify-center gap-x-3 text-xs">
              {areas.map((a) => <span key={a.title} className="flex items-center gap-1"><span aria-hidden className="inline-block size-2.5 rounded-sm border-2" style={{ borderColor: a.color }} />{a.title}</span>)}
            </p>
          )}
          {chance && (
            <p role="status" className="flex flex-wrap justify-center gap-x-3 text-xs tabular-nums">
              <span>{chanceMapText(chance, band)}</span>
              {chances.length > 0 && STEPS.map((s) => <span key={s.text} className="flex items-center gap-1"><span aria-hidden className="inline-block size-2.5 rounded-sm border border-line" style={{ background: s.color }} />{s.text}</span>)}
            </p>
          )}
          {heardOn.show && <p role="status" className="text-center text-xs tabular-nums">{heardCall ? heardText(heardMe, { ...heardOn, band: heardBand }, whom) : heardOn.other ? "Select a spot to see who heard it" : "Set your callsign in Settings to see who heard you"}</p>}
          {beaconsOn && <p className="text-center text-xs tabular-nums">{cwShown ? beaconText(turn, band) : "The beacons send in CW, which is not shown"}</p>}
          {gifts && (
            <p role="group" aria-label="Gift route" className="flex flex-wrap items-center justify-center gap-x-3 text-xs tabular-nums">
              <span>{giftText(gifts, tick)}</span>
              {(gifts.at ?? gifts.next?.at) && <Button size="sm" variant="ghost" onClick={() => {
                const at = project(projection, (gifts.at ?? gifts.next!.at))
                if (at) setView((now) => clampView({ center: at, zoom: Math.max(now.zoom, 3) }))
              }}>{gifts.at ? "Find the sleigh" : "Show the first stop"}</Button>}
            </p>
          )}
          {skyOn.aurora && (
            <p className="flex flex-wrap justify-center gap-x-3 text-xs tabular-nums">
              <span className="text-muted">{aurora && lights.length ? `Aurora overhead at ${aurora.at.slice(11, 16)} UTC:` : aurora ? "No aurora forecast for now" : skyProblem.aurora ? "" : offline ? "No aurora forecast while offline" : "Asking for the aurora…"}</span>
              {lights.length > 0 && auroraLegend.map((l) => <span key={l.text} className="flex items-center gap-1"><span aria-hidden className="inline-block size-2.5 rounded-sm" style={{ background: l.color }} />{l.text}</span>)}
              {skyProblem.aurora && <span className="text-amber">{skyProblem.aurora}</span>}
            </p>
          )}
          {skyOn.radar && (
            <p className="flex flex-wrap justify-center gap-x-3 text-xs tabular-nums">
              <span className={radarAge?.late ? "text-amber" : "text-muted"}>{radarAge?.text ?? (skyProblem.radar ? "" : offline ? "No weather radar while offline" : "Asking for the weather radar…")}</span>
              {rain.length > 0 && radarLegend.map((l) => <span key={l.text} className="flex items-center gap-1"><span aria-hidden className="inline-block size-2.5 rounded-sm" style={{ background: l.color }} />{l.text}</span>)}
              {skyProblem.radar && <span className="text-amber">{skyProblem.radar}</span>}
            </p>
          )}
          {skyOn.usable && (
            <p className="flex flex-wrap justify-center gap-x-3 text-xs tabular-nums">
              <span className={usableAge && usableAge.late ? "text-amber" : "text-muted"}>{usableAge ? usableAge.text : skyProblem.usable ? "" : offline ? "No highest usable frequency while offline" : "Asking for the state of the ionosphere…"}</span>
              {usable && reach.length > 0 && usableLegend(usable, skyOn.usable).map((l) => <span key={l.text} className="flex items-center gap-1"><span aria-hidden className="inline-block size-2.5 rounded-sm" style={{ background: l.color }} />{l.text}</span>)}
              {skyProblem.usable && <span className="text-amber">{skyProblem.usable}</span>}
            </p>
          )}
          {skyOn.sun && (
            <div role="group" aria-label="The sun" className="flex flex-col items-center gap-1 text-xs">
              {sun?.view === skyOn.sunView ? (
                <>
                  <button type="button" aria-pressed={sunBig} title={sunBig ? "Make it small" : "Make it large"} className={sunBig ? "w-full max-w-[640px]" : "w-40"} onClick={() => setSunBig(!sunBig)}>
                    <img src={sun.picture} alt={`The sun at ${Number(sun.view)} ångströms. The time it was taken is written in the picture.`} className="block w-full" />
                  </button>
                  <span className="text-muted">NOAA, asked {ageText(sun.fetchedMs, Date.now())}</span>
                </>
              ) : !skyProblem.sun && <span className="text-muted">{offline ? "No picture of the sun while offline" : "Asking for the picture of the sun…"}</span>}
              {skyProblem.sun && <span className="text-amber">{skyProblem.sun}</span>}
            </div>
          )}
          {skyOn.weather && (
            <div role="group" aria-label="Space weather" className="flex flex-wrap justify-center gap-x-3 text-xs tabular-nums">
              {weather ? (
                <>
                  {warning(weather, Date.now()) && <strong className="text-amber">{warning(weather, Date.now())}</strong>}
                  {skyFacts(weather).map(([name, value]) => <span key={name}><span className="text-muted">{name}</span> {value}</span>)}
                  {outlook(weather, Date.now()) && <span>{outlook(weather, Date.now())}</span>}
                  <span className="text-muted">NOAA, asked {ageText(weather.fetchedMs, Date.now())}</span>
                </>
              ) : !skyProblem.weather && <span className="text-muted">{offline ? "No space weather was kept for offline use" : "Asking for the space weather…"}</span>}
              {[skyProblem.weather, ...(weather?.problems ?? [])].filter(Boolean).map((p) => <span key={p} className="text-amber">{p}</span>)}
            </div>
          )}
          {display.moon && <p className="text-center text-xs tabular-nums text-muted">{data.home ? moonText(data.home, utc) : "Set a profile grid to see where the moon stands"}</p>}
        </div>
        <div className="flex min-h-48 min-w-0 flex-col gap-2">
          {panel && !overMap && (
            // In one column this opens below the map, past the end of the window.
            <div ref={intoView} className="flex max-h-[45vh] flex-col gap-3 overflow-auto rounded border border-line p-3">
              <Button size="sm" variant="ghost" className="self-start" onClick={() => setOverMap(true)}>Overlay on map</Button>
              {controls}
            </div>
          )}
          {inspected && middleOf && (
            <div className="flex max-h-[45vh] shrink-0 flex-col gap-2 overflow-auto rounded border border-line p-3">
              <CellCard inspection={inspected} now={utc} onLookup={onLookup} onDetach={kept.includes(cell!) ? undefined : () => {
                setKept([...kept, cell!].slice(-6))
                setCell(null)
              }} onClose={() => setCell(null)} />
              {(() => {
                const code = placeAt(middleOf)?.state?.code
                const states = regions.award === "was" || regions.award === "provinces"
                const row = colored.find((r) => (states ? r.region.code === code : isInside(r.region, middleOf)))
                return row && <p className="text-xs">{regionTitle(row)}</p>
              })()}
              <SunCard position={middleOf} utc={utc} home={data.home} days={days} label="Sun" />
              {data.home && (
                <label className="text-xs text-muted">Greyline for the next{" "}
                  <select className={FIELD} value={days} onChange={(e) => setDays(Number(e.target.value))}>{[1, 3, 7, 14, 30].map((d) => <option key={d} value={d}>{d === 1 ? "24 hours" : `${d} days`}</option>)}</select>
                </label>
              )}
            </div>
          )}
          {kept.length > 0 && (
            <div className="flex max-h-[40vh] shrink-0 flex-col gap-3 overflow-auto rounded border border-line p-3" role="group" aria-label="Kept grids">
              {kept.map((locator) => {
                const inspection = look(locator)
                return inspection && <CellCard key={locator} inspection={inspection} now={utc} onLookup={onLookup} onClose={() => setKept(kept.filter((k) => k !== locator))} />
              })}
            </div>
          )}
          {members.length > 0 && (
            <div role="group" aria-label="Stations at one place" className="flex max-h-40 shrink-0 flex-wrap items-center gap-1 overflow-auto rounded border border-line p-2 text-sm">
              <span className="text-muted">{entityOf(members[0]!)}, {members.length} spots here:</span>
              {members.map((r) => <Button key={r.key} size="sm" variant={r === selected ? "default" : "ghost"} aria-pressed={r === selected} className="font-mono" onClick={() => select(r)}>{r.observation.label}{r.observation.frequencyHz ? ` ${(r.observation.frequencyHz / 1e6).toFixed(3)}` : ""}</Button>)}
              <Button size="sm" variant="ghost" onClick={() => setGroup([])}>Close</Button>
            </div>
          )}
          <div aria-live="polite" className="flex flex-wrap items-center gap-2 text-sm">
            {selected ? (
              <>
                <span className="font-mono">{selected.observation.label}</span>
                <span>{layers[selected.observation.layer as keyof typeof layers]} · {selected.observation.source}</span>
                {selected.observedAt !== undefined && selected.observation.layer !== "places" && <span>{new Date(selected.observedAt).toISOString().slice(0,16).replace("T"," ")} UTC</span>}
                {spot && (
                  <span className="text-muted">
                    {[
                      spot.entity,
                      ...spot.activations.map((a) => [a.reference ?? a.program, a.name, activationNote(a)].filter(Boolean).join(" ")),
                      ...spot.watched, ...spot.needs,
                    ].filter(Boolean).join(" · ")}
                  </span>
                )}
                {selected.location.kind !== "unknown" && <Button size="sm" variant="ghost" onClick={() => middle(selected)}>Center</Button>}
                {spot && tuned(spot) && <span className="text-amber">Tuned</span>}
                {spot ? <><Button size="sm" onClick={() => onDraft(spot)}>Draft</Button>
                  <Button size="sm" variant="ghost" aria-haspopup="menu" onClick={(e) => onMenu(e, allSpots.indexOf(spot), "call")}>Actions…</Button></>
                  : contact && !["heardme", "beacons", "places"].includes(selected.observation.layer) && <Button size="sm" onClick={() => onContact(Number(contact))}>Open contact</Button>}
                {selected.observation.layer === "places" && <Button size="sm" variant="ghost" onClick={() => onAt(selected.observation.sourceId)}>I am here</Button>}
                {selected.observation.layer === "heardme" && <><span className="text-muted">{inLog(selected.observation.label)}</span><Button size="sm" variant="ghost" onClick={() => onLookup(selected.observation.label)}>Look up in the log</Button></>}
              </>
            ) : "Select a grid or station to review it."}
            {calling.length > 0 && <Button size="sm" variant="ghost" onClick={() => setView(fitView(projection, calling, 16) ?? WHOLE_MAP)}>Fit to spots</Button>}
            {places.length > 0 && !hidden.has("places") && <Button size="sm" variant="ghost" onClick={() => setView(fitView(projection, places, 256) ?? WHOLE_MAP)}>Fit to parks and summits</Button>}
            {view.zoom > 1 && <Button size="sm" variant="ghost" onClick={() => setView(WHOLE_MAP)}>Whole map</Button>}
          </div>
          <StationList distanceUnit={mapUnit} rows={rows} selectedKey={selected?.key} onSelect={select} label="Log contacts and spots" className="min-h-0" />
        </div>
      </div>
    </section>
  )
}
