import { useEffect, useReducer, useRef, useState, type ReactNode } from "react"
import { ArrangePanels, Button, canPicture, cn, RecordingList, StationOffer, UpdatePanel, useWindowPicture, useZoom, WorkspaceView, ZoomControl, type Zoom } from "@fathom/ui"
import { applyTheme, isThemeName, THEME_GROUPS, themeLabel } from "@fathom/theme"
import { BUILT_IN_PALETTES, findPalette, PALETTES_KEY, readUserPalettes, type BandMarker } from "@fathom/waterfall"
import { redact } from "@fathom/ui/support"

import { eventsShown } from "./events.ts"
import type { Backend, Depth, Detail, Mail, Order, RadioView, Ready, Transfers, WinlinkView } from "./api.ts"
import { Composer, type Progress } from "./Composer.tsx"
import { clockOff, EMPTY, hear, frameAbout, howText, isCq, khz, rawHex, rowLine, sent, signed, slotsAt, slotsText, utcTime, withoutOld, type Decodes, type Offer, type Row, type Signal } from "./decodes.ts"
import { isActive } from "./files.ts"
import { FilesPanel } from "./FilesPanel.tsx"
import { FIELD, Layer } from "./Layer.tsx"
import { adifMode, appName, names } from "./contact.ts"
import { topsOf, isBpsk, widthOf, DEPTHS, DETAILS, FLOORS_DB, SPANS_DB, STEPS_HZ, isLocal, isPacket, isBroadcast, changed, textName, isOne, isPeriods, isFt, isJs8, MAX_CLOCK_MS, MAX_TX_S, MODES, clockText, fileName, RECORD_MIN, recordingName, orderOf, otherTurn, PERIOD, periodAt, readingOf, readingSince, taking as takingOf, readyFor, NO_ORDER, readSettings, saveSettings, sourceOf, GAIN_DB, modeName, passChange, hasOwnSound, ownSound, whyNotPicture, pictureOrder, whyNotSend, type Settings } from "./settings.ts"
import { newMail } from "./mail.ts"
import { HelpPanel } from "./HelpPanel.tsx"
import { digitalReport } from "./report.ts"
import { MailPanel } from "./MailPanel.tsx"
import { NOTHING, unreadOf } from "./winlink.ts"
import { WinlinkPanel } from "./WinlinkPanel.tsx"
import { hearStation, homeOf, NONE, readStations, saveStations, type Stations } from "./stations.ts"
import { BeaconList } from "./BeaconList.tsx"
import { awayText, bandThen, beaconLine, beaconOf, hearBeacons, latest, NO_BEACONS, ownBeacon, readBeacons, saveBeacons, wattsText, type Beacon, type Beacons, type Dial } from "./beacons.ts"
import { StationsPanel } from "./StationsPanel.tsx"
import { FrequencyPanel } from "./FrequencyPanel.tsx"
import { Scope } from "./Scope.tsx"
import { heardOn, modeFor, dialText, placeAt, placesFor, planMode, PLAN_MODES, readPlan, rigMode, savePlan } from "./plan.ts"
import { TimePanel } from "./TimePanel.tsx"
import { VoicePanel } from "./VoicePanel.tsx"
import { HellPanel } from "./HellPanel.tsx"
import { SsdvPanel } from "./SsdvPanel.tsx"
import { takeSsdv, type Ssdv } from "./ssdv.ts"
import { HELL, takeColumns, type Line } from "./strips.ts"
import { hearVoice, NO_VOICE } from "./voice.ts"
import type { TimeSecond } from "./timesignal.ts"
import { ChartPanel } from "./ChartPanel.tsx"
import { FaxPlan } from "./FaxPlan.tsx"
import { justOver, toBase64, toPng, type Coming } from "./keep.ts"
import { chartName, isOpen as isComing, readCharts, toRgba, saveCharts, takeChart, type Chart } from "./charts.ts"
import { CardGain } from "./CardGain.tsx"
import { CardPanel } from "./CardPanel.tsx"
import { PicturePanel } from "./PicturePanel.tsx"
import { isOpen, readShots, saveShots, shotName, takePicture, type Shot } from "./shots.ts"
import { windowZoom } from "./zoom.ts"
import { PANELS, type Workspace } from "./panels.ts"
import { Waterfall, type Feed, type Kept } from "./Waterfall.tsx"
import { dialFor, GUIDES_S, LOWS_HZ, sideOf, SPEEDS } from "./raster.ts"

const reduce = (state: Decodes, act: Parameters<typeof hear>[1] | { type: "clear" } | { type: "old"; periodMs: number | null } | { type: "sent"; order: Order; text: string }) => {
  if (act.type === "clear") return { ...state, rows: [] }
  if (act.type === "old") return withoutOld(state, act.periodMs)
  if (act.type !== "sent") return hear(state, act)
  const { mode, center_hz } = act.order
  const period = PERIOD[mode]
  // Listed like the messages around it: the start of its period, and its lowest tone.
  return period
    ? sent(state, Math.floor((Date.now() + act.order.clock_ms) / period.ms) * period.ms, center_hz - period.widthHz / 2, mode, act.text)
    : sent(state, Date.now(), center_hz, mode, act.text)
}

const isPicture = (order: Order | null) => order !== null && (order.picture !== undefined || order.mode === "tune")

const NO_TONES: { hz: number; name: string }[] = []
const FAX_TONES = [{ hz: 1500, name: "Black" }, { hz: 2300, name: "White" }]
/** The sync pulse, black and white: where they should be, or where those of the picture coming in are. */
const tonesOf = (shots: Shot[]) => {
  const now = shots.at(-1)
  const off = now && isOpen(now) ? now.offHz : 0
  return [{ hz: 1200 + off, name: "Sync" }, { hz: 1500 + off, name: "Black" }, { hz: 2300 + off, name: "White" }]
}

export function App({ backend }: { backend: Backend }) {
  const [settings, setSettings] = useState(readSettings)
  /** The operator's call, grid and name, to keep them out of a report. */
  const [own, setOwn] = useState<string[]>([])
  const ownNow = useRef(own)
  ownNow.current = own
  const [decodes, dispatch] = useReducer(reduce, EMPTY)
  const zoom = useZoom(windowZoom)
  const [now, setNow] = useState(() => Date.now())
  const [live, setLive] = useState<{ source: string; rateHz: number } | null>(null)
  const [level, setLevel] = useState<{ peak_db: number; clipped: boolean } | null>(null)
  const [problem, setProblem] = useState<string | null>(null)
  // Closed, while it goes on listening. What could send waits until it is back.
  const [hidden, setHidden] = useState(false)
  const [files, setFiles] = useState<Transfers>({ call: null, entries: [], problem: null })
  const [mail, setMail] = useState<Mail>({ call: null, inbox: [], outbox: [], problem: null })
  const [winlink, setWinlink] = useState<WinlinkView>({ internet: false, messages: [], doing: null, ended: null, problem: null })
  // Only here, and gone with the window.
  const [winlinkPassword, setWinlinkPassword] = useState("")
  const [winlinkDraft, setWinlinkDraft] = useState(NOTHING)
  const [open, setOpen] = useState<"frequency" | "files" | "mail" | "winlink" | "stations" | "settings" | "help" | "recordings" | null>(null)
  const [stations, setStations] = useState<Stations>(() => (backend.preview ? NONE : readStations(Date.now())))
  // Written a moment after the last packet, not with each one.
  useEffect(() => {
    if (backend.preview) return
    const timer = setTimeout(() => saveStations(stations, Date.now()), 2000)
    return () => clearTimeout(timer)
  }, [backend, stations])
  const [beacons, setBeacons] = useState<Beacons>(() => (backend.preview ? NO_BEACONS : readBeacons(Date.now())))
  useEffect(() => {
    if (!backend.preview && beacons !== NO_BEACONS) saveBeacons(beacons, Date.now())
  }, [backend, beacons])
  const [shots, setShots] = useState<Shot[]>([])
  const pictures = settings.mode === "sstv"
  const time = settings.mode === "wwv"
  const fax = settings.mode === "wefax"
  const beaconing = settings.mode === "wspr"
  const speech = settings.mode === "freedv"
  const letters = settings.mode in HELL
  const [voice, setVoice] = useState(NO_VOICE)
  // The grid is kept with the messages to send.
  useEffect(() => {
    if (fax || beaconing) backend.macros(null).then((m) => setGrid(m.station.mygrid), () => {})
  }, [backend, fax, beaconing, open])
  const [charts, setCharts] = useState<Chart[]>([])
  const [packed, setPacked] = useState<Ssdv[]>([])
  const [strips, setStrips] = useState<Line[]>([])
  const [order, setOrder] = useState(NO_ORDER)
  const [waiting, setWaiting] = useState(false)
  useEffect(() => {
    if (backend.preview) return
    let gone = false
    void readCharts().then((old) => !gone && setCharts((now) => (now.length ? now : old)))
    return () => {
      gone = true
    }
  }, [backend])
  // Each chart once it is over, and again when it was put straight.
  const kept = JSON.stringify(charts.filter((c) => !isComing(c) && !c.test).map((c) => [c.key, c.fit]))
  const keptBefore = useRef("[]")
  useEffect(() => {
    if (backend.preview || kept === keptBefore.current) return
    const timer = setTimeout(() => {
      keptBefore.current = kept
      void saveCharts(charts)
    }, 500)
    return () => clearTimeout(timer)
  }, [backend, kept])
  const [second, setSecond] = useState<TimeSecond | null>(null)
  // Those of the last time, under what came since.
  useEffect(() => {
    if (backend.preview) return
    let gone = false
    void readShots().then((old) => !gone && setShots((now) => (now.length ? now : old)))
    return () => {
      gone = true
    }
  }, [backend])
  // Rows are not worth a write. Whole pictures are.
  const whole = shots.filter((s) => !isOpen(s) && !s.test).map((s) => s.key).join()
  const written = useRef("")
  useEffect(() => {
    if (backend.preview || whole === written.current) return
    written.current = whole
    void saveShots(shots)
  }, [backend, whole, shots])
  // Each picture and chart that came in goes to the folder once, as it came.
  const coming = useRef<Coming>({ shots: [], charts: [] })
  const folder = settings.pictureFolder
  useEffect(() => {
    const over = justOver(coming.current, shots, charts)
    coming.current = over.coming
    if (!folder) return
    const keep = async (name: string, rgba: Shot["rgba"], width: number, height: number) => {
      try {
        const path = await backend.keepPicture(folder, name, await toBase64(await toPng(rgba, width, height)))
        setNote({ text: `Saved ${fileName(path)}`, path })
      } catch (e) {
        setProblem(`The picture was not saved to the folder: ${String(e)}`)
      }
    }
    for (const s of over.shots) void keep(shotName(s), s.rgba, s.width, s.height)
    for (const c of over.charts) void keep(chartName(c), toRgba(c.gray), c.width, c.rows)
  }, [backend, folder, shots, charts])
  const [mailTo, setMailTo] = useState("")
  const [told, setRadio] = useState<RadioView | null>(null)
  /** On the dial that the mode in use hears. */
  const radio = heardOn(told, settings.secondDial)
  /** When the list of the station's events was closed. What was there at the start is old. */
  const [eventsClosed, setEventsClosed] = useState(Date.now)
  useEffect(() => {
    if (open === "help") backend.macros(null).then(({ station: s }) => setOwn([s.mycall, s.mygrid, s.myname, settings.mailCall, settings.winlinkCall]), () => {})
  }, [open])
  const dial = useRef<number | null>(null)
  /** From the dial to the middle of the chosen signal. */
  const tones = useRef(0)
  tones.current = settings.reverse ? -settings.centerHz : settings.centerHz
  const cropping = useRef(false)
  cropping.current = settings.cropCharts
  dial.current = settings.radio && radio?.connected && !radio.stale && radio.hz ? radio.hz : null
  /** Where the dial stood lately, for the band of what is read at the end of a period. */
  const dials = useRef<Dial[]>([])
  useEffect(() => {
    dials.current = [...dials.current.slice(-50), { hz: dial.current, sinceMs: Date.now() }]
  }, [dial.current])
  const [plan, setPlan] = useState(readPlan)
  /** The mode was changed and the dial has not been moved since. */
  const [moved, setMoved] = useState(false)
  const [grid, setGrid] = useState<string>()
  const [hover, setHover] = useState<number | null>(null)
  const [pinned, setPinned] = useState<number | null>(null)
  /** A recording being played in place of the usual source. */
  const [file, setFile] = useState<string | null>(null)
  /** A recording has its own times, so its lines get none. */
  const playing = useRef(false)
  const testing = useRef(false)
  useEffect(() => {
    playing.current = file !== null
    testing.current = settings.source === "test"
  }, [file, settings.source])
  const [played, setPlayed] = useState<{ seconds: number; of: number } | null>(null)
  /** The recording under way. */
  /** The input went away and is tried again. */
  const [away, setAway] = useState(false)
  const [recording, setRecording] = useState<{ seconds: number; room_s: number | null } | null>(null)
  /** Why the station does not get messages. */
  const [unshared, setUnshared] = useState<string | null>("looking for the station")
  /** What was done, and the file it left. */
  // For the log for diagnosis, without calls and places.
  useEffect(() => {
    if (problem) backend.logNote(redact(problem, ownNow.current)).catch(() => {})
  }, [backend, problem])
  const [note, setNote] = useState<{ text: string; path?: string } | null>(null)
  /** What this computer's clock lacks, by the signals. */
  const [clockMs, setClockMs] = useState(0)
  const feed = useRef<Feed | null>(null)
  const lines = useRef<Kept[]>([])
  const [space, setSpaceNow] = useState(() => PANELS.read(localStorage))
  const setSpace = (next: Workspace) => {
    PANELS.save(localStorage, next)
    setSpaceNow(next)
  }
  const [progress, setProgress] = useState<Progress>(null)
  // Texts that other apps of the station ask for. Off at each start.
  const [taking, setTaking] = useState(false)
  const asReady = useRef<Ready | null>(null)
  const ordered = useRef<Order | null>(null)
  /** Pictures are being written, not looked at. */
  const [cards, setCards] = useState(false)

  const change = (next: Partial<Settings>) => setSettings((old) => {
    const all = changed(old, next)
    saveSettings(all)
    return all
  })

  useEffect(() => {
    applyTheme(settings.theme)
  }, [settings.theme])
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(timer)
  }, [])

  // The page listens before it asks for anything, so nothing is missed.
  const [ready, setReady] = useState(false)
  useEffect(() => {
    let gone = false
    const ends: (() => void)[] = []
    Promise.all([
      backend.onHeard((heard) => {
        if (gone) return
        if (heard.type === "line") return feed.current?.push(heard, playing.current ? null : Date.now())
        if (heard.type === "level") return setLevel(heard)
        if (heard.type.startsWith("picture") || heard.type === "started" || heard.type === "away" || heard.type === "ended") {
          setShots((all) => takePicture(all, heard, playing.current || testing.current ? null : dial.current, testing.current && !playing.current))
        }
        if (heard.type === "columns" || (heard.type === "signal" && heard.mode in HELL) || heard.type === "started" || heard.type === "away" || heard.type === "ended") setStrips((all) => takeColumns(all, heard))
        if (heard.type === "columns") return
        if (heard.type === "chart_waiting") return setWaiting(true)
        if (heard.type.startsWith("chart") || heard.type === "started" || heard.type === "away" || heard.type === "ended") {
          setWaiting(false)
          setCharts((all) => takeChart(all, heard, playing.current || testing.current ? null : dial.current, testing.current && !playing.current, cropping.current))
        }
        if (heard.type.startsWith("voice") || heard.type === "speaker" || heard.type === "started" || heard.type === "away" || heard.type === "ended") {
          setVoice((v) => hearVoice(v, heard, playing.current || testing.current))
        }
        if (heard.type === "time_second") return setSecond(heard)
        if (heard.type === "no_ticks" || heard.type === "started" || heard.type === "away" || heard.type === "ended") setSecond(null)
        if (heard.type === "station") return setStations((all) => hearStation(all, heard, playing.current || testing.current))
        if (heard.type === "recording") return setRecording(heard)
        if (heard.type === "recorded") {
          setRecording(null)
          const kept = !heard.why?.includes("not recorded")
          return setNote({ text: `${heard.why ? `The recording ended: ${heard.why}. ` : ""}${kept ? `Saved ${fileName(heard.path)}` : ""}`.trim(), ...(kept && { path: heard.path }) })
        }
        if (heard.type === "playing") return setPlayed(heard)
        // Back to the usual source.
        if (heard.type === "played") return setFile(null)
        if (heard.type === "started" || heard.type === "ended") setAway(false)
        if (heard.type === "away") {
          setAway(true)
          setLive(null)
          setLevel(null)
        }
        if (heard.type === "started") setLive({ source: heard.source, rateHz: heard.rate_hz })
        if (heard.type === "ended") {
          setLive(null)
          setLevel(null)
          setPlayed(null)
          if (heard.why) {
            setProblem(heard.why)
            setFile(null)
          }
        }
        // Another band may bring stations whose clocks are right.
        if (heard.type === "retuned") setClockMs(0)
        if (heard.type === "period" && heard.mode === "wspr" && !heard.left_out) {
          const trial = playing.current || testing.current
          // A transmission lasts 111 s of the two minutes.
          const band = trial ? null : bandThen(dials.current, heard.start_ms, heard.start_ms + 112_000)
          setBeacons((all) => hearBeacons(all, heard.messages, heard.start_ms, band, trial))
        }
        if (heard.type === "ssdv") return setPacked((all) => takeSsdv(all, heard))
        if (heard.type === "packet") return dispatch({ ...heard, ...reader.current })
        // The place of the tones counts from the dial, down from it in lower sideband.
        dispatch(heard.type === "navtex" && dial.current !== null && !playing.current && !testing.current ? { ...heard, radioHz: dial.current + tones.current } : heard)
      }),
      backend.onMail((view) => !gone && setMail(view)),
      backend.onWinlink((view) => !gone && setWinlink(view)),
      backend.onTransfers((view) => !gone && setFiles(view)),
      backend.onSharing((why) => !gone && setUnshared(why)),
      backend.onUpdates((view) => !gone && view.newer && setNote({ text: `Version ${view.newer.version} is out. See Settings` })),
      backend.onHidden((now) => !gone && setHidden(now)),
      backend.onRadio((view) => !gone && setRadio(view)),
      backend.onAsked((text) => {
        if (gone || !asReady.current || !("as" in asReady.current)) return
        ordered.current = { ...asReady.current.as, text }
        setProblem(null)
        setProgress("asking")
      }),
      backend.onTaking((why) => {
        if (gone) return
        setTaking(false)
        setProblem(`Texts from devices are not taken any more: ${why}`)
      }),
      backend.onSending((news) => {
        if (gone) return
        if (news.type === "waiting") return setProgress({ startsAt: news.starts_ms })
        if (news.type === "started") {
          setProgress({ seconds: news.seconds, endsAt: Date.now() + 1000 * news.seconds, through: news.through })
          if (ordered.current && !isPicture(ordered.current)) dispatch({ type: "sent", order: ordered.current, text: news.text })
          return
        }
        setProgress(null)
        ordered.current = null
        const why = { sent: null, stopped: news.keyed ? "Sending was stopped before the end" : null, station: "The station ended the transmission", watchdog: "The watchdog ended the transmission", failed: `Not sent: ${news.why}` }[news.outcome]
        if (why) setProblem(news.outcome === "failed" && news.keyed ? `Sending failed: ${news.why}` : why)
      }),
    ]).then((all) => {
      if (gone) all.forEach((end) => end())
      else {
        ends.push(...all)
        setReady(true)
      }
    })
    return () => {
      gone = true
      ends.forEach((end) => end())
    }
  }, [backend])

  const source = JSON.stringify(file === null ? sourceOf(settings) : { kind: "file", path: file })
  // The text that was made for the box, and whom it is for.
  const [draft, setDraft] = useState<{ to: string; text: string } | null>(null)
  /** The announced signal that was taken last. */
  const [taken, setTaken] = useState<Offer | null>(null)
  const reading = JSON.stringify(readingSince(readingOf(settings, clockMs, time ? dial.current : null, order, draft?.to || null), taken))
  const wanted = useRef(reading)
  const gain = useRef(settings.gainDb)
  useEffect(() => {
    if (gain.current === settings.gainDb) return
    gain.current = settings.gainDb
    backend.inputGain(settings.gainDb).catch(() => {})
  }, [backend, settings.gainDb])
  const detail = useRef(settings.detail)
  useEffect(() => {
    if (detail.current === settings.detail) return
    detail.current = settings.detail
    backend.waterfallDetail(settings.detail).catch(() => {})
  }, [backend, settings.detail])
  useEffect(() => {
    if (!ready || !(settings.running || file !== null)) return
    setProblem(null)
    backend.listen(JSON.parse(source), JSON.parse(wanted.current), gain.current, detail.current).catch((e) => setProblem(String(e)))
    return () => {
      backend.stopListening().catch(() => {})
    }
  }, [backend, ready, settings.running || file !== null, source])
  useEffect(() => {
    if (!ready) return
    setUnshared("looking for the station")
    backend.share(settings.share).catch((e) => setProblem(String(e)))
  }, [backend, ready, settings.share])
  useEffect(() => {
    if (!ready) return
    setRadio(null)
    backend.followRadio(settings.radio).catch((e) => setProblem(String(e)))
  }, [backend, ready, settings.radio])
  useEffect(() => {
    if (ready) backend.useSecondDial(settings.secondDial).catch((e) => setProblem(String(e)))
  }, [backend, ready, settings.secondDial])
  // Picked in another app: marked here, and nothing is written or sent.
  const elsewhere = settings.followPicks ? radio?.picked ?? null : null
  const sayPicked = (call: string, hz: number | null) => void backend.stationPicked(call, hz, adifMode(settings.mode) ?? "").catch(() => {})
  const side = sideOf(radio?.mode ?? "")
  // A recording and the test signals were not received where the dial is.
  const air = dial.current !== null && side !== null && file === null && settings.source !== "test" ? { dialHz: dial.current, side } : null
  // The logger's stations, over the radio's own band only.
  const marked = settings.markers && radio?.markers.length && file === null && settings.source !== "test"
    ? { markers: radio.markers, now, onLog: (m: BandMarker) => {
        sayPicked(m.call, m.freq_hz)
        backend.draft({ call: m.call, hz: m.freq_hz, mode: m.mode ?? "", utcMs: Date.now(), note: m.note ?? "" }).catch((e) => setProblem(String(e)))
      } }
    : null
  // A pass that another app follows. A transmission or a recording that is played ends first.
  const pass = radio?.wanted ?? null
  // Told with each frame. A recording and the test signals are not of the satellite that is up.
  const reader = useRef<Pick<Row, "read" | "from" | "played">>({})
  reader.current = { read: modeName(settings.mode) ?? settings.mode, played: file !== null, ...(pass?.mode === settings.mode && file === null && settings.source !== "test" && { from: pass.target }) }
  const turn = file === null && !progress ? passChange(settings, pass) : null
  const turning = JSON.stringify(turn)
  useEffect(() => {
    if (turning === "null") return
    change(JSON.parse(turning))
    setMoved(false)
  }, [turning])
  // The dial came to rest at a place of the plan. Where it stood at the start changes nothing.
  const rested = useRef<{ hz: number; second: boolean } | null>(null)
  const tunedTo = settings.followDial && !settings.before && !pass && file === null && !progress && settings.source !== "test" ? dial.current : null
  const { mode: modeNow, region: regionNow, secondDial } = settings
  useEffect(() => {
    if (tunedTo === null) return
    const timer = setTimeout(() => {
      const before = rested.current
      rested.current = { hz: tunedTo, second: secondDial }
      // Listening on the other dial is no tuning.
      const mode = before === null || before.hz === tunedTo || before.second !== secondDial ? null : modeFor(plan, regionNow, tunedTo, modeNow)
      if (!mode) return
      change({ mode })
      setMoved(false)
    }, 1000)
    return () => clearTimeout(timer)
  }, [tunedTo, plan, modeNow, regionNow, secondDial])
  // Another mode in the same audio does not close the sound device.
  useEffect(() => {
    if (wanted.current === reading) return
    wanted.current = reading
    setSecond(null)
    if (ready) backend.readAs(JSON.parse(reading)).catch((e) => setProblem(String(e)))
  }, [backend, ready, reading])
  useEffect(() => {
    if (!ready) return
    const addr = settings.files && !hidden ? settings.modem.replace("localhost", "127.0.0.1") : null
    backend.transfers({ op: "modem", addr }).catch((e) => setFiles((f) => ({ ...f, problem: String(e) })))
  }, [backend, ready, hidden, settings.files, settings.modem])
  useEffect(() => {
    if (!ready) return
    const addr = settings.mail && !hidden ? settings.tnc.replace("localhost", "127.0.0.1") : null
    backend.mail({ op: "tnc", addr, call: settings.mailCall }).catch((e) => setMail((m) => ({ ...m, problem: String(e) })))
  }, [backend, ready, hidden, settings.mail, settings.tnc, settings.mailCall])
  useEffect(() => {
    if (ready) backend.winlink({ op: "look" }).catch((e) => setWinlink((w) => ({ ...w, problem: String(e) })))
  }, [backend, ready])
  useEffect(() => {
    if (ready) backend.keepListening(settings.keepOpen).catch((e) => setProblem(String(e)))
  }, [backend, ready, settings.keepOpen])

  const palette = findPalette(settings.palette, readUserPalettes(localStorage.getItem(PALETTES_KEY)))
  // One signal at a chosen place, whether or not it can be answered.
  const one = isOne(settings.mode) || isBroadcast(settings.mode) || isBpsk(settings.mode)
  const periods = isPeriods(settings.mode)
  const here = decodes.signals[0]
  const width = widthOf(settings.mode)
  const passband = speech ? { lowHz: 1030, highHz: 1905 } : width ? { lowHz: settings.centerHz - width / 2, highHz: settings.centerHz + width / 2 } : one && here ? { lowHz: here.centerHz - here.widthHz / 2, highHz: here.centerHz + here.widthHz / 2 } : null
  const pick = (signal: Signal) => {
    // The mark goes away with the choice, so the pointer never leaves it.
    setHover(null)
    if (!one && !periods) change({ mode: signal.mode, centerHz: Math.round(signal.centerHz) })
  }
  const takeOffer = (offer: Offer) => {
    setTaken(offer)
    change(takingOf(offer))
  }
  // A signal that is gone takes its pin along, so new ones are not hidden.
  useEffect(() => {
    if (pinned !== null && !decodes.signals.some((s) => s.id === pinned)) setPinned(null)
  }, [pinned, decodes.signals])
  const moveClock = (ms: number) => setClockMs(Math.round(Math.max(-MAX_CLOCK_MS, Math.min(MAX_CLOCK_MS, ms))))
  // The answer to a message, in the other station's silent periods.
  const answer = async (row: Row | null) => {
    try {
      const reply = await backend.periodText(settings.mode, row && { text: row.text, snrDb: row.snrDb ?? 0 }, isFt(settings.mode) ? settings.contest : null)
      setDraft(reply)
      setProblem(null)
      if (row && !isJs8(row.mode)) change({ turn: otherTurn(row.mode, row.atMs) })
      if (row && file === null && settings.source !== "test") sayPicked(reply.to, row.radioHz ?? null)
    } catch (e) {
      setProblem(String(e))
    }
  }
  /** Our own WSPR message. Only text, until Send. */
  const writeBeacon = async (dbm = settings.powerDbm) => {
    try {
      const { mycall, mygrid } = (await backend.macros(null)).station
      if (!mycall?.trim() || !mygrid?.trim()) throw Error("Set your call and grid under Edit messages first")
      setDraft({ to: "", text: ownBeacon(mycall, mygrid, dbm) })
      setProblem(null)
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e))
    }
  }
  // Remembers the order, so the row that shows it has its place and mode.
  const [sender] = useState<Backend>(() => ({
    ...backend,
    async send(order) {
      ordered.current = order
      setProblem(null)
      setProgress("asking")
      try {
        await backend.send(order)
      } catch (e) {
        setProgress(null)
        throw e
      }
    },
  }))
  // Texts of other apps go out as this window would send them, while that is on.
  const nowReady = JSON.stringify(readyFor(settings, clockMs, file !== null))
  useEffect(() => {
    asReady.current = JSON.parse(nowReady) as Ready
    if (taking) backend.takeRequests(asReady.current, false).catch(() => {})
  }, [backend, nowReady, taking])
  const take = async () => {
    try {
      await backend.takeRequests(taking ? null : asReady.current, true)
      setTaking(!taking)
      setProblem(null)
    } catch (e) {
      setProblem(`Texts from devices cannot be taken: ${String(e)}`)
    }
  }
  const sendPicture = (order: Order | null) => {
    if (order && !progress && file === null && !whyNotPicture(settings, 0)) sender.send(order).catch((e) => setProblem(String(e)))
  }
  // A picture or a tone belongs to the mode it was sent from.
  useEffect(() => {
    if (!pictures) return
    return () => {
      if (isPicture(ordered.current)) backend.stopSending().catch(() => {})
    }
  }, [backend, pictures])
  const record = async () => {
    setNote(null)
    try {
      if (recording !== null) return await backend.record(null, 0)
      const path = await backend.pickSave(recordingName(Date.now(), settings.recordSmall))
      // Exactly the name chosen: the dialog asked before writing over a file.
      if (path) await backend.record(path, 60 * settings.recordMin, radio?.connected && !radio.stale && radio.hz ? radio.hz : null, modeName(settings.mode) ?? "")
    } catch (e) {
      setProblem(String(e))
    }
  }
  const saveText = async (text: string, title?: string) => {
    setNote(null)
    try {
      const path = await backend.pickSave(textName(Date.now(), title))
      if (!path) return
      await backend.saveText(path, `${text.trimEnd()}\n`)
      setNote({ text: `Saved ${fileName(path)}`, path })
    } catch (e) {
      setProblem(String(e))
    }
  }
  const savePicture = async (name: string, png: Blob) => saveAs(name, await toBase64(png))
  const saveAs = async (name: string, picture: string) => {
    setNote(null)
    try {
      const path = await backend.pickSave(name)
      if (!path) return
      await backend.savePicture(path, picture)
      setNote({ text: `Saved ${fileName(path)}`, path })
    } catch (e) {
      setProblem(String(e))
    }
  }
  const picturePath = useRef<string | null>(null)
  useWindowPicture("fathomdigital", canPicture() ? {
    take: backend.windowPicture,
    save: async (name, png) => {
      const path = (picturePath.current = await backend.pickSave(name))
      if (path) await backend.savePicture(path, await toBase64(png))
      return path !== null
    },
  } : null, (text) => setNote({ text, path: picturePath.current ?? undefined }))
  const play = async () => {
    setNote(null)
    if (file !== null) return setFile(null)
    try {
      setFile(await backend.pickFile())
    } catch (e) {
      setProblem(String(e))
    }
  }
  const transferring = files.entries.find(isActive)
  // Only offered: choosing a mode does not move the radio by itself.
  const plans = planMode(settings.mode)
  const offer = moved && plans && settings.radio && radio?.connected && !radio.stale && file === null ? placeAt(placesFor(plan, plans, settings.region), radio.hz).go : null

  const scopePart = settings.scope && (
    <Scope
      backend={backend} settings={settings} onSettings={change} palette={palette} plan={plan} region={settings.region} mode={plans ?? null}
      dialHz={settings.radio && radio?.connected && !radio.stale && radio.hz ? radio.hz : null} audioHz={settings.topHz} side={side} onProblem={setProblem}
      marked={marked}
      onTune={settings.radio && radio?.connected && !radio.stale && !settings.locked && !progress ? (hz, rig) => backend.tune(hz, rig && rigMode(rig, radio.mode)).catch((e) => setProblem(String(e))) : null}
    />
  )
  const waterfallPart = (
    <Waterfall
      feed={feed} kept={lines} look={{ ...settings, palette }} signals={one ? [] : decodes.signals} tones={pictures ? tonesOf(shots) : fax ? FAX_TONES : NO_TONES} chosen={hover} pinned={pinned} passband={passband} locked={settings.locked}
      air={settings.airScale ? air : null} marked={marked && air && { ...marked, air }}
      onTune={air && (one || periods) && !settings.locked && !progress && settings.running ? (hz) => backend.tune(Math.round(dialFor(air, hz, settings.centerHz)), null).catch((e) => setProblem(String(e))) : null}
      events={settings.radio ? eventsShown(radio?.events ?? [], settings.events, eventsClosed) : []}
      onEventsClose={() => {
        // Always goes on with the next problem, so closing it is no surprise later.
        if (settings.events === "on") change({ events: "problems" })
        setEventsClosed(Date.now())
      }}
      onHover={setHover} onSignal={(s) => (periods ? undefined : settings.locked ? setPinned((old) => (old === s.id ? null : s.id)) : pick(s))} onPlace={(hz) => (one || periods) && change({ centerHz: Math.min(3900, Math.max(100, hz)) })}
    />
  )
  const readingPart = (
    <>
      {pictures && !cards && <PicturePanel shots={shots} onSave={savePicture} onLog={backend.draft} onDelete={(key) => setShots((all) => all.filter((s) => s.key !== key))} onCards={() => setCards(true)} />}
      {pictures && cards && (
        <CardPanel
          backend={backend} shots={shots} dialHz={radio?.connected && !radio.stale ? radio.hz : null} progress={progress} now={now} onBack={() => setCards(false)}
          whyNot={(seconds) => (file === null ? whyNotPicture(settings, seconds) : "A recording is playing, so sending is off")}
          onSend={(format, rgb, words) => sendPicture(pictureOrder(settings, format, words, rgb))} onTune={() => sendPicture(pictureOrder(settings, "tune", "Tune tone"))}
        />
      )}
      {time && <TimePanel second={second} live={file === null && settings.source !== "test"} clockMs={clockMs} onClock={moveClock} radio={settings.radio && radio?.connected && !radio.stale ? radio : null} running={settings.running || file !== null} backend={backend} onForget={() => setSecond(null)} />}
      {speech && <VoicePanel voice={voice} settings={settings} onSettings={change} running={live !== null} backend={backend} />}
      {fax && (
        <ChartPanel
          charts={charts} waiting={waiting} live={live !== null}
          plan={(open) => (
            <FaxPlan
              open={open} picks={settings.faxPicks} onPicks={(faxPicks) => change({ faxPicks })} here={homeOf(grid)} radio={settings.radio && radio?.connected && !radio.stale ? radio : null}
              running={live !== null && file === null && settings.source !== "test"} newest={charts.at(-1)} backend={backend} now={now}
            />
          )}
          crop={settings.cropCharts} onCrop={(cropCharts) => change({ cropCharts })}
          onSave={savePicture} onOrder={(start) => setOrder((old) => ({ order: old.order + 1, start }))}
          onFit={(key, fit) => setCharts((all) => all.map((c) => (c.key === key ? { ...c, fit } : c)))} onDelete={(key) => setCharts((all) => all.filter((c) => c.key !== key))}
        />
      )}
      {letters && <HellPanel mode={settings.mode} lines={strips} running={live !== null} onClear={() => setStrips([])} onSave={savePicture} />}
      {!pictures && !time && !fax && !speech && !letters && <DecodeColumn above={isPacket(settings.mode) && <SsdvPanel pictures={packed} onSave={saveAs} onDelete={(key) => setPacked((all) => all.filter((p) => p.key !== key))} />} beacons={beaconing ? latest(beacons, now) : null} onForget={() => setBeacons(new Map())} home={homeOf(grid)} units={settings.units} elsewhere={elsewhere} decodes={decodes} shared={!settings.share ? null : !isFt(settings.mode) ? `${modeName(settings.mode)} is not sent to the station` : file !== null || settings.source === "test" ? "Not sent to the station" : unshared ? `Not sent to the station: ${unshared}` : "Sent to the station"} live={file === null} mode={settings.mode} clockMs={clockMs} onClock={moveClock} passband={passband} pinned={pinned} onPin={setPinned} onOld={() => dispatch({ type: "old", periodMs: PERIOD[settings.mode]?.ms ?? null })} periods={periods} one={one} hover={hover} onHover={setHover} onPick={pick} onTake={takeOffer} onClear={() => dispatch({ type: "clear" })} onAnswer={answer} onSave={settings.mode === "pocsag" ? null : saveText} />}
    </>
  )
  return (
    <div className="flex h-screen min-w-0 flex-col bg-abyss text-ink">
      <header className="flex min-h-12 flex-wrap items-center gap-2 border-b border-line bg-panel px-4 py-1">
        <h1 className="font-semibold">FathomDigital</h1>
        {backend.preview && <span className="rounded-md border border-line px-2 py-0.5 text-xs font-medium text-muted" title="Preview mode uses simulated station data">Preview</span>}
        <select aria-label="Mode" className={FIELD} value={settings.mode} onChange={(e) => {
          change({ mode: e.target.value })
          setMoved(true)
        }}>
          {MODES.map((f) => (
            <optgroup key={f.label} label={f.label}>
              {f.modes.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
            </optgroup>
          ))}
        </select>
        {(one || periods) && (
          <label className="flex items-center gap-1 text-sm text-muted">
            <input
              type="number" min={100} max={3900} step={settings.stepHz} disabled={settings.locked} className={cn(FIELD, "w-20 font-mono")} aria-label={periods ? "Place to send at, in hertz" : "Signal place in hertz"} title={periods ? "Where you send. Click the waterfall to change it." : undefined} value={settings.centerHz}
              onChange={(e) => {
                const hz = Number(e.target.value)
                if (hz >= 100 && hz <= 3900) change({ centerHz: hz })
              }}
            />
            Hz
          </label>
        )}
        {(one || periods) && (
          <select aria-label="Step" title="How far the arrows of the place move it" className={FIELD} value={settings.stepHz} onChange={(e) => change({ stepHz: Number(e.target.value) })}>
            {STEPS_HZ.map((s) => <option key={s} value={s}>±{s}</option>)}
          </select>
        )}
        <label className="flex items-center gap-1 text-sm text-muted" title="Clicks on the waterfall do not move the chosen place or mode">
          <input type="checkbox" checked={settings.locked} onChange={(e) => change({ locked: e.target.checked })} />Lock
        </label>
        <Button size="sm" variant="ghost" className="font-mono" title="Frequencies and the radio" onClick={() => setOpen("frequency")}>
          {settings.radio && radio?.hz ? `${dialText(radio.hz)} ${radio.mode}${settings.secondDial ? ", second dial" : ""}` : "Frequency"}
        </Button>
        {offer && (
          <Button size="sm" variant="outline" title={`Tune the radio to ${PLAN_MODES[plans!]}`} onClick={() => {
            setMoved(false)
            backend.tune(offer.hz, rigMode(offer.rig, radio!.mode)).catch((e) => setProblem(String(e)))
          }}>Tune to {dialText(offer.hz)}</Button>
        )}
        {pass && (settings.mode === pass.mode ? <span className="text-xs text-muted">{pass.target} is up</span> : modeName(pass.mode) ? (
          <Button size="sm" variant="outline" disabled={!!progress} title="Another app follows it and says which mode reads it" onClick={() => change({ mode: pass.mode })}>{pass.target} is up: {modeName(pass.mode)}</Button>
        ) : <span className="text-xs text-muted">{pass.target} is up. This version has no {pass.mode}.</span>)}
        <Button size="sm" variant={settings.running ? "outline" : "default"} onClick={() => change({ running: !settings.running })}>
          {settings.running ? "Stop listening" : "Listen"}
        </Button>
        {(recording !== null || (live && file === null && settings.mode !== "pocsag")) && (
          <Button size="sm" variant="ghost" className={cn(recording !== null && "text-amber")} title={recording === null ? "Keep what is received in a file" : undefined} onClick={record}>
            {recording === null ? "Record…" : `Stop recording ${clockText(recording.seconds)}`}
          </Button>
        )}
        <Button size="sm" variant="ghost" title="What the Fathom apps recorded on this computer" onClick={() => setOpen("recordings")}>Recordings</Button>
        <Button size="sm" variant="ghost" title={file === null ? "Read a WAV or Opus file in place of the live audio" : "Go back to the live audio"} onClick={play}>{file === null ? "Play recording…" : "Stop playing"}</Button>
        <span role="status" className="min-w-0 truncate text-xs text-muted">
          {live && played ? `Playing ${live.source}, ${clockText(played.seconds)} of ${clockText(played.of)}` : live ? `${live.source}, ${live.rateHz} Hz` : away ? "Waiting for the input to come back" : settings.running ? "Not receiving" : "Receive is off"}
        </span>
        {live && level && (
          <span className={cn("font-mono text-xs", level.clipped ? "text-amber" : "text-muted")} title="Loudest sample, below full scale">
            {level.clipped ? "Too loud" : `${Math.round(level.peak_db)} dBFS`}
          </span>
        )}
        <span className="ml-auto font-mono text-sm">{utcTime(now)} UTC</span>
        <Button size="sm" variant="ghost" onClick={() => {
          // The grid is kept with the messages to send.
          backend.macros(null).then((m) => setGrid(m.station.mygrid), () => {})
          setOpen("stations")
        }}>Stations{stations.size ? ` (${stations.size})` : ""}</Button>
        <Button size="sm" variant="ghost" onClick={() => {
          setMailTo("")
          setOpen("mail")
        }}>Mail{newMail(mail) ? ` (${newMail(mail)})` : ""}</Button>
        <Button size="sm" variant="ghost" onClick={() => {
          // The command line may have changed them.
          backend.winlink({ op: "look" }).catch(() => {})
          setOpen("winlink")
        }}>Winlink{winlink.doing ? " …" : unreadOf(winlink) ? ` (${unreadOf(winlink)})` : ""}</Button>
        <Button size="sm" variant="ghost" onClick={() => setOpen("files")}>
          Files{transferring?.size ? ` ${Math.floor((100 * transferring.done) / transferring.size)}%` : ""}
        </Button>
        <Button size="sm" variant="ghost" onClick={() => setOpen("settings")}>Settings</Button>
        <Button size="sm" variant="ghost" onClick={() => setOpen("help")}>Help</Button>
      </header>
      {problem && (
        <p role="alert" className="flex items-center justify-between border-b border-line bg-panel px-4 py-1 text-sm text-amber">
          {problem}
          <Button size="sm" variant="ghost" onClick={() => setProblem(null)}>Dismiss</Button>
        </p>
      )}
      {recording?.room_s != null && (
        <p role="alert" className="border-b border-line bg-panel px-4 py-1 text-sm text-amber">
          The disk has room for {clockText(recording.room_s)} more of this recording. It ends before the disk is full.
        </p>
      )}
      {note && (
        <p role="status" className="flex items-center justify-between border-b border-line bg-panel px-4 py-1 text-sm">
          {note.text}
          <span className="flex items-center gap-2">
            {note.path && <Button size="sm" variant="ghost" onClick={() => backend.showFile(note.path!).catch((e) => setProblem(String(e)))}>Show in its folder</Button>}
            <Button size="sm" variant="ghost" onClick={() => setNote(null)}>Dismiss</Button>
          </span>
        </p>
      )}
      {space.on ? (
        <main className="flex min-h-0 flex-1 flex-col">
          <WorkspaceView
            set={PANELS} all={space} onChange={setSpace} empty="Every panel is hidden. Settings show them."
            draw={(id) => id === "scope"
              ? scopePart || <p className="p-3 text-sm text-muted">The band scope is off. Settings turn it on.</p>
              // A panel fills its place, whatever the page is wide.
              : <div className="flex h-full min-h-0 flex-col [&>section]:w-full! [&>section]:flex-1! [&>section]:border-0!">{id === "waterfall" ? waterfallPart : readingPart}</div>}
          />
        </main>
      ) : (
        <main className="flex min-h-0 flex-1 flex-col min-[960px]:flex-row">
          <div className="flex min-h-0 min-w-0 flex-1 flex-col">
            {scopePart}
            {waterfallPart}
          </div>
          {readingPart}
        </main>
      )}
      <Composer
        backend={sender} pictures={pictures} whyNot={(text) => (file === null ? whyNotSend(settings, text) : "A recording is playing, so sending is off")} orderOf={(text) => (file === null ? orderOf(settings, text, clockMs) : null)}
        periods={periods ? { power: beaconing ? { dbm: settings.powerDbm, onDbm: (powerDbm) => {
          change({ powerDbm })
          void writeBeacon(powerDbm)
        }, onWrite: () => writeBeacon() } : null, contest: isFt(settings.mode) ? settings.contest : null, onContest: isFt(settings.mode) ? (contest) => change({ contest }) : null, turn: isJs8(settings.mode) ? null : settings.turn, onTurn: (turn) => change({ turn }), draft, onCq: () => answer(null) } : null}
        elsewhere={elsewhere}
        log={{ rows: decodes.rows, mode: settings.mode, dialHz: file === null && radio?.connected && !radio.stale && radio.hz ? radio.hz : null, contest: radio?.contest ?? null }}
        follow={settings.loggerExchange} onFollow={() => change({ loggerExchange: !settings.loggerExchange })}
        taking={taking} onTake={take} progress={progress} now={now} onSave={saveText} onProblem={setProblem}
      />
      {open === "frequency" && (
        <Layer title="Frequencies" onClose={() => setOpen(null)}>
          <FrequencyPanel backend={backend} sending={progress !== null} radio={radio} settings={settings} onSettings={change} plan={plan} onProblem={setProblem} onPlan={(next) => {
            setPlan(next)
            savePlan(next)
          }} />
        </Layer>
      )}
      {open === "recordings" && (
        <Layer title="Recordings" onClose={() => setOpen(null)}>
          <RecordingList read={backend.recordings} forget={backend.forgetRecording} open={{ name: "Play", can: (r) => r.kind !== "iq" && /\.(wav|opus)$/i.test(r.file), go: (r) => {
            setNote(null)
            setFile(r.file)
            setOpen(null)
          } }} />
        </Layer>
      )}
      {open === "files" && (
        <Layer title="Files" onClose={() => setOpen(null)}>
          <FilesPanel backend={backend} view={files} settings={settings} onSettings={change} />
        </Layer>
      )}
      {open === "mail" && (
        <Layer title="Mail" onClose={() => setOpen(null)}>
          <MailPanel backend={backend} view={mail} to={mailTo} settings={settings} onSettings={change} />
        </Layer>
      )}
      {open === "winlink" && (
        <Layer title="Winlink" onClose={() => setOpen(null)}>
          <WinlinkPanel backend={backend} view={winlink} settings={settings} onSettings={change} password={winlinkPassword} onPassword={setWinlinkPassword} draft={winlinkDraft} onDraft={setWinlinkDraft} />
        </Layer>
      )}
      {open === "stations" && (
        <Layer title="Packet stations" wide onClose={() => setOpen(null)}>
          <StationsPanel
            stations={stations} home={homeOf(grid)} settings={settings} onSettings={change} onClear={() => setStations(NONE)}
            onMessage={(call) => {
              setMailTo(call)
              setOpen("mail")
            }}
          />
        </Layer>
      )}
      {open === "help" && (
        <Layer title="Help" onClose={() => setOpen(null)}>
          <HelpPanel report={{
            known: own,
            make: () => digitalReport({ settings, rateHz: live?.rateHz ?? null, radio, problem, files: files.problem, mail: mail.problem, unshared, winlink: winlink.problem !== null, known: own }, Date.now(), navigator.userAgent),
            save: async (text) => {
              const path = await backend.pickSave(textName(Date.now(), "Report"))
              return path && backend.saveText(path, text)
            },
          }} log={{ look: backend.log, openFolder: backend.showDataFolder, known: own }} />
        </Layer>
      )}
      {open === "settings" && (
        <Layer title="Settings" onClose={() => setOpen(null)}>
          <SettingsPanel backend={backend} settings={settings} onSettings={change} zoom={zoom} space={space} onSpace={setSpace} />
        </Layer>
      )}
    </div>
  )
}

function DecodeColumn({ above, beacons, onForget, home, units, elsewhere, decodes, shared, live, mode, clockMs, onClock, passband, pinned, onPin, onOld, periods, one, hover, onHover, onPick, onTake, onClear, onAnswer, onSave }: {
  /** The latest from each station, in WSPR. */
  /** Over the text. */
  above: ReactNode
  beacons: Beacon[] | null
  onForget: () => void
  home: ReturnType<typeof homeOf>
  units: Settings["units"]
  /** Write text to a file, or null when it is not kept. */
  onSave: ((text: string, title?: string) => void) | null
  decodes: Decodes
  /** What becomes of FT8 and FT4 messages, when they are to be shared. */
  shared: string | null
  /** Not a recording: its periods are those of the clock. */
  live: boolean
  mode: string
  clockMs: number
  onClock: (ms: number) => void
  passband: { lowHz: number; highHz: number } | null
  /** Only this signal's text is shown. */
  pinned: number | null
  onPin: (id: number | null) => void
  /** Take away what is no longer on the waterfall. */
  onOld: () => void
  /** The mode is read a period at a time. */
  periods: boolean
  /** Only one signal is being read. */
  one: boolean
  hover: number | null
  onHover: (id: number | null) => void
  onPick: (signal: Signal) => void
  onTake: (offer: Offer) => void
  /** The station that is picked in another app. */
  elsewhere: RadioView["picked"]
  onClear: () => void
  onAnswer: (row: Row) => void
}) {
  const list = useRef<HTMLOListElement>(null)
  const follow = useRef(true)
  const [said, setSaid] = useState("")
  const [stations, setStations] = useState(false)
  const { period } = decodes
  const newest = periods ? decodes.rows.findLast((r) => r.dtS !== undefined)?.atMs ?? null : null
  // Stations begin WSPR one or two seconds into the minute, so only more is worth a word.
  const late = clockOff(period)
  const off = mode === "wspr" && Math.abs(late ?? 0) < 1.5 ? null : late
  const shown = pinned === null ? decodes.rows : decodes.rows.filter((r) => r.signal === pinned || r.signal === null)
  const slots = periods && live && passband ? slotsText(slotsAt(decodes, PERIOD[mode]!.ms, passband.lowHz, passband.highHz)) : ""
  const count = periods ? period?.count ?? 0 : decodes.signals.length
  const heard = `${count} ${periods ? "message" : "signal"}${count === 1 ? "" : "s"}`
  useEffect(() => {
    if (follow.current) list.current?.scrollTo({ top: list.current.scrollHeight })
  }, [decodes.rows, pinned, stations])
  const listed = beacons && stations ? beacons.length : shown.length
  const lines = () => (beacons && stations ? beacons.map((b) => beaconLine(b, home, units)) : shown.map(rowLine)).join("\n")
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(lines())
      setSaid("Copied")
    } catch {
      setSaid("Could not copy")
    }
  }
  return (
    <section aria-label="Decodes" className="flex min-h-0 flex-1 flex-col border-line max-[959px]:border-t min-[960px]:w-[360px] min-[960px]:flex-none min-[960px]:border-l">
      <div className="flex h-8 shrink-0 items-center gap-1 border-b border-line px-2 text-xs text-muted">
        <span className="mr-auto whitespace-nowrap">{!periods ? heard : period ? `${utcTime(period.startMs)}, ${heard}` : "Waiting for a whole period"}</span>
        <span role="status">{said}</span>
        <Button size="sm" variant="ghost" className="h-6" disabled={!listed} onClick={copy}>Copy all</Button>
        <Button size="sm" variant="ghost" className="h-6" disabled={!decodes.rows.length} title={periods ? "Remove all but the last two periods" : "Remove the text of signals that are gone"} onClick={onOld}>Clear older text</Button>
        {onSave && <Button size="sm" variant="ghost" className="h-6" disabled={!listed} title="Keep this text in a file" onClick={() => onSave(lines())}>Save…</Button>}
        <Button size="sm" variant="ghost" className="h-6" disabled={!decodes.rows.length} onClick={onClear}>Clear</Button>
      </div>
      {periods && off !== null && (
        <p role="status" className="border-b border-line px-2 py-1 text-xs text-amber">
          Signals start {Math.abs(off).toFixed(1)} s {off > 0 ? "late" : "early"}. {live ? "Set this computer's clock, or " : "The recording has another start: "}
          <button type="button" className="underline hover:text-ink" onClick={() => onClock(clockMs - 1000 * off)}>follow the signals</button>.
        </p>
      )}
      {periods && shared && <p className="border-b border-line px-2 py-1 text-xs text-muted">{shared}</p>}
      {periods && live && <PeriodBar mode={mode} clockMs={clockMs} onClock={onClock} />}
      {slots && <p className="border-b border-line px-2 py-1 text-xs text-muted" title="At the place where you send, by the last two periods">{slots}</p>}
      {pinned !== null && (
        <p className="flex items-center justify-between border-b border-line px-2 text-xs text-muted">
          Only the signal at {Math.round(decodes.signals.find((s) => s.id === pinned)?.centerHz ?? 0)} Hz
          <Button size="sm" variant="ghost" className="h-6" onClick={() => onPin(null)}>Show all</Button>
        </p>
      )}
      {beacons && (
        <div role="group" aria-label="What to list" className="flex gap-1 border-b border-line px-2 text-xs">
          <Button size="sm" variant="ghost" className={cn("h-6", !stations && "text-foam")} aria-pressed={!stations} onClick={() => setStations(false)}>Every message</Button>
          <Button size="sm" variant="ghost" className={cn("h-6", stations && "text-foam")} aria-pressed={stations} onClick={() => setStations(true)}>Latest from each station{beacons.length ? ` (${beacons.length})` : ""}</Button>
        </div>
      )}
      {above}
      {beacons && stations ? <BeaconList beacons={beacons} home={home} units={units} onClear={onForget} /> : <>
      {beacons ? (
        <div aria-hidden className={cn(BEACON_ROW, "border-b border-line px-2 text-muted")}>
          <span>UTC</span><span className="text-right">dB</span><span className="text-right">DT</span><span className="text-right">Hz</span><span className="text-right">Drift</span><span>Message</span><span className="text-right">{units === "imperial" ? "Miles" : "km"}</span>
        </div>
      ) : periods && (
        <div aria-hidden className={cn(PERIOD_ROW, "border-b border-line px-2 text-muted")}>
          <span>UTC</span><span className="text-right">dB</span><span className="text-right">DT</span><span className="text-right">Hz</span><span>Message</span>
        </div>
      )}
      <ol
        ref={list}
        tabIndex={0}
        aria-label="Decoded text"
        className="min-h-0 flex-1 overflow-y-auto px-2 py-1 font-mono text-sm"
        onScroll={(e) => {
          const { scrollTop, scrollHeight, clientHeight } = e.currentTarget
          follow.current = scrollHeight - scrollTop - clientHeight < 40
        }}
      >
        {!decodes.rows.length && <li className="font-sans text-muted">Decoded text appears here.</li>}
        {shown.map((row, n) => (
          <DecodeRow key={row.key} row={row} away={(grid) => awayText(home, grid, units)} first={row.atMs !== shown[n - 1]?.atMs} old={newest !== null && row.atMs < newest - PERIOD[mode]!.ms} signal={one ? undefined : decodes.signals.find((s) => s.id === row.signal && (row.dtS !== undefined || s.centerHz === row.hz))} elsewhere={elsewhere && names(row.text, elsewhere.call) ? `Picked in ${appName(elsewhere.app)}` : undefined} marked={hover !== null && row.signal === hover} onHover={onHover} onPick={onPick} onTake={onTake} pinned={pinned !== null} onPin={onPin} onAnswer={onAnswer} onSave={onSave} />
        ))}
      </ol>
      </>}
    </section>
  )
}

/** Which period runs, how far it is, and the correction of the clock. */
function PeriodBar({ mode, clockMs, onClock }: { mode: string; clockMs: number; onClock: (ms: number) => void }) {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 250)
    return () => clearInterval(timer)
  }, [])
  const { turn, part, secondsLeft } = periodAt(mode, now, clockMs)
  return (
    <div className="flex h-8 shrink-0 items-center gap-2 border-b border-line px-2 text-xs text-muted">
      <span className="w-9">{turn === "even" ? "Even" : "Odd"}</span>
      <progress aria-label="Period" className="h-1.5 min-w-0 flex-1 accent-foam" max={1} value={part} />
      <span className="w-[4ch] text-right font-mono">{secondsLeft} s</span>
      <span role="group" aria-label="Clock for the periods" title="Added to this computer's clock for the periods. The clock itself is not set." className={cn("flex items-center", clockMs !== 0 && "text-amber")}>
        <Button size="sm" variant="ghost" className="h-6 px-1" aria-label="Periods earlier" onClick={() => onClock(clockMs + 100)}>◂</Button>
        <span className="w-[7ch] whitespace-nowrap text-center font-mono">{signed(clockMs / 1000, 1)} s</span>
        <Button size="sm" variant="ghost" className="h-6 px-1" aria-label="Periods later" onClick={() => onClock(clockMs - 100)}>▸</Button>
        {clockMs !== 0 && <Button size="sm" variant="ghost" className="h-6 px-1" onClick={() => onClock(0)}>Normal</Button>}
      </span>
    </div>
  )
}

/** One message of a period, and the headings above them. */
const PERIOD_ROW = "grid grid-cols-[8ch_3ch_5ch_4ch_1fr_auto] gap-x-2 border-l-2 border-transparent pl-1 font-mono text-xs leading-5"
const BEACON_ROW = "grid grid-cols-[5ch_3ch_4ch_4ch_5ch_1fr_5ch] gap-x-2 border-l-2 border-transparent pl-1 font-mono text-xs leading-5"

function DecodeRow({ away, elsewhere, onSave, row, first, old, signal, marked, pinned, onHover, onPick, onTake, onPin, onAnswer }: { onTake: (offer: Offer) => void; /** How far a square is, in words. */ away: (grid: string) => string | null; /** Another app picked its station, in words. */ elsewhere?: string; onSave: ((text: string, title?: string) => void) | null; pinned: boolean; onPin: (id: number) => void; row: Row; /** The first of its period. */ first: boolean; /** From before the last two periods. */ old: boolean; signal?: Signal; marked: boolean; onHover: (id: number | null) => void; onPick: (signal: Signal) => void; onAnswer: (row: Row) => void }) {
  if (row.kind === "note") return <li className="py-1 font-sans text-xs text-amber">{utcTime(row.atMs)} {row.text}</li>
  if (row.kind === "announced") {
    const { offer } = row
    return (
      <li className="flex flex-wrap items-baseline gap-x-2 border-l-2 border-foam py-1 pl-2 font-sans text-xs">
        <span className="font-mono text-muted">{utcTime(row.atMs)}</span>
        <span>Mode ID: {row.text}, {Math.round(row.hz!)} Hz</span>
        {offer && <button type="button" className="ml-auto text-foam hover:underline" title="Change to this mode and place. The last minute is read again from the end of the ID." onClick={() => onTake(offer)}>Read this</button>}
      </li>
    )
  }
  const cq = isCq(row.text) && row.kind !== "sent" && row.title === undefined
  const beacon = row.mode === "wspr" ? beaconOf(row.text) : null
  if (beacon) {
    const far = away(beacon.grid)
    const out = row.kind === "sent"
    return (
      <li
        className={cn(BEACON_ROW, first && "border-t border-t-line", marked && "border-l-foam bg-wash", elsewhere && "bg-wash font-semibold", out && "border-l-amber", old && "text-muted")}
        title={row.how && howText(row.how).words}
        onPointerEnter={() => signal && onHover(signal.id)}
        onPointerLeave={() => onHover(null)}
      >
        <span className="text-muted">{utcTime(row.atMs).slice(0, 5)}</span>
        <span className="text-right text-muted" title={out ? "Sent" : "Strength in dB"}>{out ? "TX" : Math.round(row.snrDb!)}</span>
        <span className="text-right text-muted" title={out ? undefined : "Seconds later than usual"}>{out ? "" : signed(row.dtS!, 1)}</span>
        <span className="text-right text-muted" title="Lowest tone in Hz">{Math.round(row.hz!)}</span>
        <span className="text-right text-muted" title="How much the frequency rose from start to end, in Hz">{row.driftHz === undefined ? "" : signed(row.driftHz, 1)}</span>
        <span className="break-words" title={`Sent with ${wattsText(beacon.dbm)}, by its own word`}>{row.text}</span>
        <span className="text-right text-muted" title={far ? `${far} from here` : !beacon.grid ? "This message has no square" : "Set your grid under Messages to see the distance"}>{out ? "" : (far?.replace(/ (km|mi)$/, "") ?? "")}</span>
      </li>
    )
  }
  if (isPeriods(row.mode)) {
    const out = row.kind === "sent"
    const how = row.how && howText(row.how)
    return (
      <li
        className={cn(PERIOD_ROW, first && "border-t border-t-line", marked && "border-l-foam bg-wash", elsewhere && "bg-wash font-semibold", out && "border-l-amber", old && "text-muted")}
        onPointerEnter={() => signal && onHover(signal.id)}
        onPointerLeave={() => onHover(null)}
      >
        <span className="text-muted">{utcTime(row.atMs)}</span>
        <span className="text-right text-muted" title={out ? "Sent" : "Strength in dB"}>{out ? "TX" : Math.round(row.snrDb!)}</span>
        <span className="text-right text-muted" title={out ? undefined : "Seconds later than usual"}>{out ? "" : signed(row.dtS!, 1)}</span>
        <span className="text-right text-muted" title="Lowest tone in Hz">{Math.round(row.hz!)}</span>
        {out || row.mode === "wspr" ? <span className="break-words">{row.text}</span> : (
          <button type="button" title={elsewhere ? `Write the answer. ${elsewhere}` : "Write the answer"} className={cn("text-left break-words hover:underline", cq && "font-medium text-amber")} onClick={() => onAnswer(row)}>{row.text}</button>
        )}
        {how && <span className="text-muted" title={how.words} aria-label={how.words}>{how.marks}</span>}
      </li>
    )
  }
  return (
    <li
      className={cn("border-l-2 border-transparent py-1 pl-2", marked && "border-foam bg-wash", elsewhere && "bg-wash font-semibold", row.kind === "repeat" && "opacity-60", row.kind === "sent" && "border-amber")}
      onPointerEnter={() => signal && onHover(signal.id)}
      onPointerLeave={() => onHover(null)}
    >
      <span className="flex gap-2 text-xs text-muted">
        <span>{utcTime(row.atMs)}</span>
        {row.radioHz !== undefined && <span title="Where the radio was tuned, with the place of the signal">{khz(row.radioHz)}</span>}
        {row.hz !== null && <span>{Math.round(row.hz)} Hz</span>}
        {row.snrDb !== null && <span>{Math.round(row.snrDb)} dB</span>}
        {elsewhere && <span className="font-sans">{elsewhere}</span>}
        <span>{row.title ?? (row.kind === "repeat" ? "repeat" : row.kind === "sent" ? `${row.mode}, sent` : row.mode)}</span>
        {row.title && !row.open && <button type="button" className="ml-auto shrink-0 font-sans hover:text-ink" onClick={() => navigator.clipboard.writeText(rowLine(row)).catch(() => {})}>Copy</button>}
        {onSave && row.title && !row.open && <button type="button" className="shrink-0 font-sans hover:text-ink" onClick={() => onSave(rowLine(row), row.title)}>Save…</button>}
        {signal && row.hz !== null && (
          <span className="ml-auto flex gap-2 font-sans">
            {!pinned && <button type="button" className="hover:text-ink" title="Show only this signal's text. The others are still read." onClick={() => onPin(signal.id)}>Pin</button>}
            <button type="button" className="hover:text-ink" onClick={() => onPick(signal)}>Read only this</button>
          </span>
        )}
      </span>
      <span className={cn("break-words whitespace-pre-wrap select-text", cq && "font-medium text-amber")}>{row.text}</span>
      {row.octets && (
        <details className="text-xs text-muted">
          <summary className="cursor-pointer font-sans">Raw frame, {row.octets.length} bytes</summary>
          <span className="flex justify-between gap-2">
            <span>{frameAbout(row)}</span>
            <button type="button" className="shrink-0 font-sans hover:text-ink" onClick={() => navigator.clipboard.writeText(`${frameAbout(row)}\n${row.text}\n${rawHex(row.octets!)}`).catch(() => {})}>Copy</button>
          </span>
          <span className="break-words select-text">{rawHex(row.octets)}</span>
        </details>
      )}
    </li>
  )
}

function SettingsPanel({ backend, settings, onSettings, zoom, space, onSpace }: { space: Workspace; onSpace: (next: Workspace) => void; backend: Backend; settings: Settings; onSettings: (change: Partial<Settings>) => void; zoom: Zoom | null }) {
  const [{ inputs, outputs, streams }, setDevices] = useState<Awaited<ReturnType<Backend["soundDevices"]>>>({ inputs: [], outputs: [], streams: [] })
  const [rigctld, setRigctld] = useState(settings.rigctld ?? "127.0.0.1:4532")
  const chosen = settings.output?.kind === "device" ? settings.output.name : null
  const [problem, setProblem] = useState("")
  const [stream, setStream] = useState(settings.stream)
  useEffect(() => {
    backend.soundDevices().then(setDevices, (e) => setProblem(String(e)))
  }, [backend])
  const row = "flex items-center justify-between gap-2 text-sm max-[400px]:flex-col max-[400px]:items-start"
  const pickFolder = async () => {
    try {
      const pictureFolder = await backend.pickFolder()
      if (pictureFolder) onSettings({ pictureFolder })
    } catch (e) {
      setProblem(String(e))
    }
  }
  return (
    <>
      <fieldset className="flex min-w-0 flex-col gap-2 text-sm">
        <legend className="pb-2 font-medium">Receive audio from</legend>
        <label className={row}>
          <span className="flex items-center gap-2"><input type="radio" name="source" checked={settings.source === "device"} onChange={() => onSettings({ source: "device" })} />Sound device</span>
          <select aria-label="Sound device" className={cn(FIELD, "w-56")} value={settings.device ?? ""} onChange={(e) => onSettings({ device: e.target.value || null, source: "device" })}>
            <option value="">System default</option>
            {settings.device && !inputs.some((i) => i.label === settings.device) && <option value={settings.device}>{settings.device} (not found)</option>}
            {inputs.map((i) => <option key={i.label} value={i.label}>{i.label}</option>)}
          </select>
        </label>
        {problem && <p className="text-xs text-amber">{problem}</p>}
        <label className={row}>
          <span className="flex items-center gap-2"><input type="radio" name="source" checked={settings.source === "stream"} onChange={() => onSettings({ source: "stream" })} />Another Fathom app</span>
          <select aria-label="Stream of another app" className={cn(FIELD, "w-56")} value={settings.streamName ?? ""} onChange={(e) => onSettings({ streamName: e.target.value || null, source: "stream" })}>
            <option value="">At the address below</option>
            {settings.streamName && !streams.some((s) => s.name === settings.streamName) && <option value={settings.streamName}>{settings.streamName} (not running)</option>}
            {streams.map((s) => <option key={s.name} value={s.name}>{s.name}, {s.from}, {s.rate_hz} Hz</option>)}
          </select>
        </label>
        {settings.streamName === null && <label className={cn(row, "pl-6")}>
          Its address
          <input
            aria-label="Stream address" className={cn(FIELD, "w-56 font-mono")} value={stream} aria-invalid={!isLocal(stream)}
            onChange={(e) => {
              setStream(e.target.value)
              if (isLocal(e.target.value)) onSettings({ stream: e.target.value })
            }}
          />
        </label>}
        <label className="flex items-center gap-2"><input type="radio" name="source" checked={settings.source === "test"} onChange={() => onSettings({ source: "test" })} />Test signals, made on this computer</label>
        {settings.source === "device" && <CardGain backend={backend} device={settings.device} className={row} />}
        <label className={row}>Gain for the decoders
          <span className="flex w-56 items-center gap-2">
            <input type="range" aria-label="Gain for the decoders" className="min-w-0 flex-1" min={-GAIN_DB} max={GAIN_DB} value={settings.gainDb} onChange={(e) => onSettings({ gainDb: Number(e.target.value) })} />
            <span className="w-14 text-right font-mono text-xs">{settings.gainDb} dB</span>
          </span>
        </label>
        <p className="text-xs text-muted">The level at the top is measured before this. When it says "Too loud", turn down the radio or the sound card.</p>
        <label className="flex items-center gap-2"><input type="checkbox" checked={hasOwnSound(settings)} onChange={(e) => onSettings(ownSound(settings, e.target.checked))} />{MODES.flatMap((f) => f.modes).find((m) => m.id === settings.mode)!.name} has its own sound input, gain, output and dial</label>
        {(settings.radio || settings.secondDial) && <label className="flex items-center gap-2"><input type="checkbox" checked={settings.secondDial} onChange={(e) => onSettings({ secondDial: e.target.checked })} />This audio is that of the radio’s second dial</label>}
        {settings.secondDial && <p className="text-xs text-muted">Frequencies are those of the second dial, and tuning moves it. The radio sends on its first dial, so sending is off. The station has to read the second dial: start it with --second-vfo.</p>}
      </fieldset>
      <fieldset className="flex min-w-0 flex-col gap-2 border-t border-line pt-4 text-sm">
        <legend className="sr-only">Sending</legend>
        <h3 className="font-medium">Sending</h3>
        <label className={row}>Sound output to the radio
          <select
            className={cn(FIELD, "w-56")} value={settings.output ? (chosen === null ? "default" : `=${chosen}`) : ""}
            onChange={(e) => onSettings({ output: e.target.value === "default" ? { kind: "default" } : e.target.value ? { kind: "device", name: e.target.value.slice(1) } : null })}
          >
            <option value="">Not chosen, sending is off</option>
            <option value="default">System default</option>
            {chosen !== null && !outputs.some((o) => o.label === chosen) && <option value={`=${chosen}`}>{chosen} (not found)</option>}
            {outputs.map((o) => <option key={o.label} value={`=${o.label}`}>{o.label}</option>)}
          </select>
        </label>
        <label className={row}>Longest message
          <select className={cn(FIELD, "w-56")} value={settings.maxTxS} onChange={(e) => onSettings({ maxTxS: Number(e.target.value) })}>
            {MAX_TX_S.map((s) => <option key={s} value={s}>{s < 120 ? `${s} seconds` : `${s / 60} minutes`}</option>)}
          </select>
        </label>
        <label className="flex items-center gap-2 text-sm" title="1.6 s of tones before the message, from which other programs learn the mode and the place. Modes without an ID are sent as usual.">
          <input type="checkbox" checked={settings.announce} onChange={(e) => onSettings({ announce: e.target.checked })} />Send the mode ID (RSID) before each message
        </label>
        <p className="text-xs text-muted">Fathom Station keys the radio, and it must allow transmitting.</p>
        <label className={row}>
          <span className="flex items-center gap-2"><input type="checkbox" checked={settings.rigctld !== null} onChange={(e) => onSettings({ rigctld: e.target.checked && isLocal(rigctld) ? rigctld : null })} />Without a station, use rigctld</span>
          <input
            aria-label="Address of rigctld" className={cn(FIELD, "w-44 font-mono")} value={rigctld} aria-invalid={!isLocal(rigctld)}
            onChange={(e) => {
              setRigctld(e.target.value)
              if (settings.rigctld !== null && isLocal(e.target.value)) onSettings({ rigctld: e.target.value })
            }}
          />
        </label>
      </fieldset>
      <label className="flex items-center gap-2 border-t border-line pt-4 text-sm">
        <input type="checkbox" checked={settings.reverse} onChange={(e) => onSettings({ reverse: e.target.checked })} />
        Reversed signal (one RTTY, QPSK, DominoEX, THOR, MFSK, Olivia, Contestia, MT63, NAVTEX or SITOR-B signal)
      </label>
      <label className={row}>FT8 and FT4 search
        <select className={cn(FIELD, "w-56")} value={settings.depth} onChange={(e) => onSettings({ depth: e.target.value as Depth })}>
          {DEPTHS.map((d) => <option key={d.id} value={d.id}>{d.name}</option>)}
        </select>
      </label>
      <label className={row}>
        <span className="flex items-center gap-2"><input type="checkbox" checked={settings.share} onChange={(e) => onSettings({ share: e.target.checked })} />Give FT8 and FT4 messages, calls in PSK and RTTY, and packet positions to the station, for the logger and the map</span>
      </label>
      <label className="flex items-center gap-2 text-sm"><input type="checkbox" checked={settings.keepOpen} onChange={(e) => onSettings({ keepOpen: e.target.checked })} />Keep listening when I close the window</label>
      <p className="text-xs text-muted">Decoding and any active recording will continue without transmitting. Reopen FathomDigital to return to this window. To quit, select Stop listening first.</p>
      <label className={row}>Recordings
        <select className={cn(FIELD, "w-56")} value={settings.recordSmall ? "opus" : "wav"} onChange={(e) => onSettings({ recordSmall: e.target.value === "opus" })}>
          <option value="wav">WAV, all of the sound</option>
          <option value="opus">Opus, small files</option>
        </select>
      </label>
      <label className={row}>Longest recording
        <select className={cn(FIELD, "w-56")} value={settings.recordMin} onChange={(e) => onSettings({ recordMin: Number(e.target.value) })}>
          {RECORD_MIN.map((m) => <option key={m} value={m}>{m < 60 ? `${m} minutes` : m === 60 ? "1 hour" : `${m / 60} hours`}</option>)}
        </select>
      </label>
      <div className={row}>
        <label className="flex shrink-0 items-center gap-2"><input type="checkbox" checked={settings.pictureFolder !== null} onChange={(e) => (e.target.checked ? void pickFolder() : onSettings({ pictureFolder: null }))} />Save received pictures and charts</label>
        {settings.pictureFolder !== null && <Button size="sm" variant="outline" className="min-w-0" title={settings.pictureFolder} onClick={() => void pickFolder()}><span className="truncate">{fileName(settings.pictureFolder)}…</span></Button>}
      </div>
      <div className="border-t border-line pt-4"><UpdatePanel {...backend.updates} /></div>
      <label className={row}>Show up to
        <select className={cn(FIELD, "w-56")} value={settings.topHz} onChange={(e) => onSettings({ topHz: Number(e.target.value) })}>
          {topsOf(settings.mode).map((hz) => <option key={hz} value={hz}>{hz} Hz</option>)}
        </select>
      </label>
      <label className={row}>Begin at
        <select className={cn(FIELD, "w-56")} value={settings.lowHz} onChange={(e) => onSettings({ lowHz: Number(e.target.value) })}>
          {LOWS_HZ.map((hz) => <option key={hz} value={hz}>{hz} Hz</option>)}
        </select>
      </label>
      <label className={row}>Waterfall shows best
        <select className={cn(FIELD, "w-56")} value={settings.detail} onChange={(e) => onSettings({ detail: e.target.value as Detail })}>
          {DETAILS.map((d) => <option key={d.id} value={d.id}>{d.name}</option>)}
        </select>
      </label>
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={settings.dim} onChange={(e) => onSettings({ dim: e.target.checked })} />Darken the waterfall beside the signal that is read
      </label>
      <label className={row}>Waterfall colors
        <select className={cn(FIELD, "w-56")} value={settings.palette} onChange={(e) => onSettings({ palette: e.target.value })}>
          {[...BUILT_IN_PALETTES, ...readUserPalettes(localStorage.getItem(PALETTES_KEY))].map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
      </label>
      <label className={row}>Waterfall speed
        <select className={cn(FIELD, "w-56")} value={settings.speed} onChange={(e) => onSettings({ speed: Number(e.target.value) })}>
          {SPEEDS.map((s) => <option key={s} value={s}>{s}×</option>)}
        </select>
      </label>
      <label className={row}>Darkest level
        <select className={cn(FIELD, "w-56")} value={settings.floorDb} onChange={(e) => onSettings({ floorDb: Number(e.target.value) })}>
          {FLOORS_DB.map((d) => <option key={d} value={d}>{d === 0 ? "Usual" : d < 0 ? `${-d} dB lower, shows more noise` : `${d} dB higher, hides more noise`}</option>)}
        </select>
      </label>
      <label className={row}>Dark to bright
        <select className={cn(FIELD, "w-56")} value={settings.spanDb} onChange={(e) => onSettings({ spanDb: Number(e.target.value) })}>
          {SPANS_DB.map((d) => <option key={d} value={d}>{d} dB</option>)}
        </select>
      </label>
      <label className={row}>UTC time lines
        <select className={cn(FIELD, "w-56")} value={settings.guideS} onChange={(e) => onSettings({ guideS: Number(e.target.value) })}>
          {GUIDES_S.map((s) => <option key={s} value={s}>{s ? `Every ${s} seconds` : "Off"}</option>)}
        </select>
      </label>
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={settings.smooth} onChange={(e) => onSettings({ smooth: e.target.checked })} />Smooth waterfall display
      </label>
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={settings.airScale} onChange={(e) => onSettings({ airScale: e.target.checked })} />Frequencies on the air above the waterfall, when the radio's dial is known
      </label>
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={settings.markers} onChange={(e) => onSettings({ markers: e.target.checked })} />Show FathomLogger stations on the waterfall and the scope
      </label>
      <label className={row}>Theme
        <select className={cn(FIELD, "w-56")} value={settings.theme} onChange={(e) => onSettings({ theme: e.target.value })}>
          {THEME_GROUPS.map((g) => (
            <optgroup key={g.label} label={g.label}>{g.themes.map((t) => <option key={t} value={t}>{themeLabel(t)}</option>)}</optgroup>
          ))}
        </select>
      </label>
      <StationOffer ask={backend.stationIdentity} own={{ theme: isThemeName(settings.theme) ? settings.theme : "system", units: settings.units }} onUse={(take) => onSettings({ ...(take.theme && { theme: take.theme }), ...(take.units && { units: take.units }) })} />
      <ArrangePanels set={PANELS} all={space} onChange={onSpace} without="Without it, the waterfall stands beside the text." />
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={settings.followPicks} disabled={!settings.radio} onChange={(e) => onSettings({ followPicks: e.target.checked })} />Mark the station that I pick in another Fathom app
      </label>
      <p className="text-xs text-muted">{settings.radio ? "Its messages stand out, and its call goes into an empty contact. Nothing is sent." : "Turn on the station's radio under Frequency first."}</p>
      {zoom && <div className={row}>Size of the contents<ZoomControl zoom={zoom} /></div>}
      <p className="text-xs text-muted">A radio is keyed only when you press Send, here, under Mail or under Files, or Connect under Winlink with a radio.</p>
    </>
  )
}
