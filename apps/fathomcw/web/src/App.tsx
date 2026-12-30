import { beep } from "./watch-tone"
import { ActivityTag, SpotHead } from "./SpotTable"
import { DbRange } from "./DbRange"
import { foldSpectrum, EMPTY_COLUMNS, binLabel, displayOf } from "./live-spectrum"
import { savedSettings, savedWaterfall, savedInputFormat, INPUT_FORMAT_KEY, savedPrefs, savedText, savedMonitor, BAND_KEY, readBand } from "./receiver-settings"
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type MouseEvent as ReactMouseEvent } from "react"
import { useSyncRef } from "./latest-ref"
import { CircleHelp, GraduationCap, Pause, Play, Radio, Settings as SettingsIcon, Upload } from "lucide-react"
import type { RecordingEntry } from "@fathom/ui/recordings"
import { ArrangePanels, Button, RecordingList, StationOffer, UpdatePanel, useWindowPicture, useZoom, WorkspaceView, ZoomControl } from "@fathom/ui"
import { isThemeName, THEME_GROUPS, themeLabel } from "@fathom/theme/names"
import { DecodeCancelled, decodeFile, isRawName, startDecoder, type DecodeUpdate } from "./decoder"
import type { LiveError, LiveIn, LiveUpdate } from "./live.worker"
import type { Analysis, Mode, Spot } from "./types"
import { RadioSetup } from "./radio"
import { stationIdentity } from "./radios"
import { openFolder } from "./folders"
import { pausedPsk, readOffline, setOffline } from "./offline"
import { type ContestView, readContest, sameContest, showAgain, unassistedWords, withoutCopy } from "./unassisted"
import { onNewer, updates } from "./updates"
import { hasTauri, readRig, rigLabel, type RigSnapshot } from "./rig-client"
import { apiToken, publishTune, recordingIsIq, rfHz, setListenerLink, spotKhz, tuneDial, tuneRadio, type TuneSettings } from "./tune"
import { frequencyTicks, noiseLevel, paintPassband, rendererStamp, rendererStatus, type RendererStatus } from "./waterfall"
import { BUILT_IN_PALETTES, PALETTES_KEY, findPalette, mergePalettes, paletteGradient, paletteWords, parsePalettes, readUserPalettes, rendererLine, writeUserPalettes, type Palette } from "@fathom/waterfall"
import { AUDIO_INPUT_KEY, deviceCameBack, deviceLabel, micConstraints, rememberedDevice, type AudioInput } from "./audio-inputs"
import {
  NATIVE_RATE_KEY,
  defaultNativeInput,
  isNativeInput,
  listNativeInputs,
  nativeRateFor,
  nativeRatesFor,
  savedNativeRate,
  startNativeCapture,
  type NativeDecodeStart,
  type NativeCapture,
  type NativeInput,
} from "./native-capture"
import { NOISE_BLANKERS, SETTINGS_KEY, readSettings, writeSettings, type NoiseBlanker } from "./ui-settings"
import { ColumnRing } from "./column-ring"
import { clearCopy, copyPieces, deleteRow, followChannels, rowText, stillDeleted, toggleLock, togglePin, unsureCalls, type CopyEntry, type DeletedRow } from "./copy-pane"
import {
  DEFAULT_SPOT_QUERY,
  applySpotFeed,
  filterSpots,
  hideSpots,
  spotKey,
  sortSpots,
  spotsToAdif,
  spotsToCsv,
  limitSpots,
  type SpotQuery,
  type SpotSort,
  type TrackedSpot,
} from "./spots-view"
import { DISPLAY_NR_LEVELS, FFT_SIZES, FFT_WINDOWS, MAX_LINE_RATE, MAX_ZOOM, MIN_LINE_RATE, WATERFALL_KEY, fractionInView, panBy, zoomAt, zoomLimit, nudgeHz, offsetHzInView, visibleBins, writeWaterfall, type DisplayNr, type FftWindow, type WaterfallView } from "./waterfall-view"
import { DOING, looksLikeCall, markCopy, nextStation, occupiedBand, labelDetail, placeStationLabels, stationAt, stationMarks, type StationMark } from "./stations"
import { AudioMonitor, MONITOR_WIDTHS, writeMonitor, MONITOR_KEY, stepWidth, widthFromEdge } from "./monitor"
import { ListenSlice, SLICE_MAX_HZ, SLICE_MIN_HZ, clampSliceWidth, stepSliceWidth } from "./listen-slice"
import {
  Recorder,
  dialFromName,
  dialFromTags,
  formatClock,
  isIqTagged,
  isIqWavName,
  readWavInfo,
  recordingName,
  type WavInfo,
} from "./recorder"
import { Drawer, Field, Group, inputClass } from "./components/Drawer"
import { DigitDial } from "./components/DigitDial"
import { SnrChart } from "./components/SnrChart"
import { SnrHistory } from "./snr-history"
import { ContextMenu, type MenuAt, type MenuItem } from "./components/ContextMenu"
import { Practice } from "./components/Practice"
import { SendPanel } from "./components/SendPanel"
import { sendPick } from "./pick"
import { splitOf, splitText, whereToCall } from "./split"
import { alternatives, alternativeText, knownCalls, trustText } from "./alternatives"
import { conversation, twoSides } from "./conversation"
import { ConversationView } from "./components/ConversationView"
import { RecentCopy } from "./components/RecentCopy"
import { fetchListenerClips, readKeep, RECENT_KEY, RecentAudio } from "./recent"
import { HelpOverlay } from "./components/HelpOverlay"
import { UtcClock } from "./components/UtcClock"
import { BANDS, bandOf, bandTarget, rememberBand } from "./bands"
import { BEACON_CALLS, BEACONS, NCDXF, TURN_MS, beaconKhz, beaconOn, nextTurnIn, whyStop } from "./beacons"
import { CALLING, PLAN_REGIONS, US_LICENSE_MARKS, addBookmark, bandPlanFor, bookmarkName, cwSegment, inCwSegment, offsetForRf, removeBookmark, renameBookmark, type PlanMark, type PlanRegion } from "./bandplan"
import { FPS_CHOICES, PREFS_KEY, SPECTRUM_MIN_PX, SPOTS_WIDTH_PX, exportSettings, readBackup, startingMode, writePrefs, type Prefs, type WaterfallRenderer } from "./prefs"
import { applyPalette, describeSystemTheme, readSystemTheme, type SystemTheme } from "./system-theme"
import { newAlerts, parseWatchList, watched, type AlertMemory } from "./watchlist"
import {
  announceClick,
  describeFeed,
  listenContactLog,
  pollContactLog,
  publishSpots,
  isOpenAddress,
  readListenerTelnet,
  readLogger,
  readDiagnostics,
  readSpotFeed,
  reportDecodeStats,
  saveSpotCall,
  saveSpotPort,
  setSpotTune,
  type LogStatus,
  type ListenerTelnet,
  type LoggerMark,
  type SpotFeedStatus,
} from "./spot-feed"
import { parseCty } from "./cty"
import { airHz, isIdentity, ppmFrom, type DialMap } from "./dial-map"
import { playedLength, RecordingPlayer } from "./player"
import { autoTune, effectiveTune, rigModeNote } from "./rig-mode"
import { countDecode, squelchChannels, type LiveCounters, type SquelchState } from "./squelch"
import { diagnosticsText } from "./diagnostics"
import { COPIES_MAX, DECODE_BAND_MAX_HZ, PITCH_MAX_HZ, PITCH_MIN_HZ, SNR_MAX_DB, SPOT_TTL_MAX_MIN, TRANSVERTER_MAX_KHZ, WPM_MAX, clampRit, rangeNote } from "./field-limits"
import { NumberInput } from "./components/NumberInput"
import { fileClock, withFileTimes } from "./recording-time"
import { bandChoices, inputProblem, inputStoppedBanner, noAudioSummary, overloadBanner, readListenerHealth, type ListenerHealth } from "./listener-health"
import { DOUBLE_CLICK_MS, clickAction, movedTooFar } from "./click-guard"
import { appName, canCopy, forgetRecording, keepRecording, openRecording, readPicked, readRecordings, sayPicked, tellStation } from "./suite"
import { PANELS } from "./panels"
import { hearBand, loggerMarkOf, readBandMarkers, sameMarkers, unheard, type BandMarker } from "./band-markers"
import { agoText, scrolled, shownLines } from "./rewind"
import { BandPictures } from "./band-pictures"
import { BandStrips } from "./components/BandStrips"
import { Occupancy, referenceOf, standingMark } from "@fathom/waterfall"
import { BandMarkerLayer, OccupancyStrip } from "@fathom/waterfall/layers"
import { HEALTH_POLL_MS, LISTENER_RETRY_MAX_MS, STATUS_HOLD_MS, describeSource, receiverSummary, statusLine } from "./status-line"
import { parseDialKhz } from "./dial-input"
import {
  configurePsk,
  describePsk,
  normalizeGrid,
  PSK_KEY,
  pskBlocker,
  readPsk,
  readPskSettings,
  type PskSettings,
  type PskStatus,
} from "./psk-reporter"
import {
  applyLogEvents,
  buildContest,
  describeStatus,
  mergeLog,
  readLog,
  readSavedLog,
  loggerStatus,
  removeContact,
  spotStatus,
  uncut,
  type Contact,
  type SpotStatus,
} from "./contest"
import { windowPicture } from "./window-picture"
import { windowZoom } from "./zoom"

const LOG_KEY = "fathom.log"
const CTY_KEY = "fathom.cty"
/** Shown on a call-shaped word that nothing backs up yet. */
const UNSURE_TITLE = "Not confirmed: heard once and not spotted, so it may be a bust"
const MASTER_KEY = "fathom.master"
const MASTER_NAME_KEY = "fathom.masterName"
const DIAL_SET = "Dial set to "

/** Each segment with where it starts in the joined text. */
function withStarts<T extends { text: string }>(segments: T[]): (T & { start: number })[] {
  let start = 0
  return segments.map((segment) => {
    const at = start
    start += segment.text.length
    return { ...segment, start: at }
  })
}
const RECORDING_DIAL = "Recording: band buttons only set the dial label; the radio was not moved."

/** Callsign lines in a MASTER.SCP file (comments start with `#` or `!`). */
function masterCallCount(text: string) {
  let count = 0
  for (const line of text.split(/\r?\n/)) {
    const token = line.trim()
    if (token && !/^[#!;/]/.test(token) && /\d/.test(token) && /[A-Z]/i.test(token)) count += 1
  }
  return count
}

/** Colours for a contest spot: dupes fade and strike out, new multipliers stand out. */
const STATUS_CLASS: Record<SpotStatus, string> = {
  dupe: "line-through opacity-50",
  mult: "font-bold text-rose-400",
  unconfirmed: "text-sky-400",
  new: "",
  unknown: "",
}

/** The room a clear frequency needs, in hertz. */
const CLEAR_HZ = 500

export default function App() {
  const [initialSettings] = useState(savedSettings)
  const [prefs, setPrefs] = useState(savedPrefs)
  const zoom = useZoom(windowZoom)
  const setPref = useCallback(<K extends keyof Prefs>(key: K, value: Prefs[K]) => setPrefs((old) => ({ ...old, [key]: value })), [])
  const [ctyText, setCtyText] = useState(() => savedText(CTY_KEY) ?? "")
  const cty = useMemo(() => (ctyText ? parseCty(ctyText) : null), [ctyText])
  const [contestLog, setContestLog] = useState<Contact[]>(() => readSavedLog(savedText(LOG_KEY)))
  const contest = useMemo(() => buildContest(contestLog, prefs.contestMults, cty), [contestLog, prefs.contestMults, cty])
  const contestOn = contestLog.length > 0 || prefs.contestMults !== "none"
  // Colors a logger sent over the spot port (SKIMMER/STATUS) win over FathomCW's own guess.
  const [loggerMarks, setLoggerMarks] = useState<LoggerMark[]>([])
  const statusOf = (callsign: string, frequencyKhz: number): SpotStatus =>
    loggerStatus({ callsign, frequencyKhz }, loggerMarks) ??
    (contestOn ? spotStatus({ callsign, frequencyKhz }, contest, { mults: prefs.contestMults, dupes: prefs.contestDupes }, cty) : "unknown")
  const [contactLogStatus, setContactLogStatus] = useState<LogStatus | null>(null)
  const [contactLogTyped, setContactLogTyped] = useState(prefs.contactLogAddress)
  const contactLogSeq = useRef(0)
  const [clearArmed, setClearArmed] = useState(false)
  const ctyRef = useRef<HTMLInputElement>(null)
  const logRef = useRef<HTMLInputElement>(null)
  const [mode, setMode] = useState<Mode>(() => startingMode(savedPrefs(), hasTauri()))
  const [settingsTab, setSettingsTab] = useState("station")
  const [helpOpen, setHelpOpen] = useState(false)
  const [practiceOpen, setPracticeOpen] = useState(false)
  const [sendOpen, setSendOpen] = useState(false)
  const [menu, setMenu] = useState<MenuAt | null>(null)
  const closeMenu = useCallback(() => setMenu(null), [])
  const [alerts, setAlerts] = useState<{ id: number; call: string; khz: number; rfHz?: number }[]>([])
  const alertMemory = useRef<AlertMemory>(new Map())
  const [systemTheme, setSystemTheme] = useState<SystemTheme | null>(null)
  const [dialKhz, setDialKhz] = useState(initialSettings.dialKhz)
  const [pitchHz, setPitchHz] = useState(initialSettings.pitchHz)
  const [pitchFromRadio, setPitchFromRadio] = useState(initialSettings.pitchFromRadio)
  const [sideband, setSideband] = useState(initialSettings.sideband)
  const [dialReference, setDialReference] = useState(initialSettings.dialReference)
  const [listener, setListener] = useState(false)
  // What the listener captures from ("rtl_tcp", "stdin pcm", "audio input") and the call it spots as.
  const [serverSource, setServerSource] = useState("")
  // The listener's source says it is running but no audio has arrived.
  const [serverStalled, setServerStalled] = useState(false)
  const [serverCall, setServerCall] = useState("")
  // The dial box while it is being typed in, so "7030." keeps its point.
  const [dialDraft, setDialDraft] = useState<string | null>(null)
  const [copies, setCopies] = useState(initialSettings.copies)
  const [sensitivity, setSensitivity] = useState(1)
  const [noiseBlanker, setNoiseBlanker] = useState<NoiseBlanker>(initialSettings.noiseBlanker)
  const [transverterKhz, setTransverterKhz] = useState(initialSettings.transverterKhz)
  const [ppm, setPpm] = useState(initialSettings.ppm)
  const dialMap = useMemo<DialMap>(() => ({ transverterKhz, ppm }), [transverterKhz, ppm])
  const dialMapRef = useRef(dialMap)
  useSyncRef(dialMapRef, dialMap)
  const [calTrueKhz, setCalTrueKhz] = useState("")
  const [iqBalance, setIqBalance] = useState(initialSettings.iqBalance)
  const iqBalanceRef = useRef(iqBalance)
  useSyncRef(iqBalanceRef, iqBalance)
  const noiseBlankerRef = useRef(noiseBlanker)
  useSyncRef(noiseBlankerRef, noiseBlanker)
  const sensitivityRef = useRef(sensitivity)
  useSyncRef(sensitivityRef, sensitivity)
  // Kept across launches, like cty.dat, so the Master.scp check stays on
  // once loaded. Never downloaded.
  const [masterText, setMasterText] = useState(() => savedText(MASTER_KEY) ?? "")
  const [masterName, setMasterName] = useState(() => (savedText(MASTER_KEY) ? savedText(MASTER_NAME_KEY) ?? "Master.scp" : ""))
  const master = useMemo(() => knownCalls(masterText), [masterText])
  const masterCalls = useMemo(() => masterCallCount(masterText), [masterText])
  // Shown beside the button: the page's error line is under the Settings drawer.
  const [masterError, setMasterError] = useState("")
  const [rawRate, setRawRate] = useState(48000)
  const [heardAnalysis, setAnalysis] = useState<Analysis | null>(null)
  const [contestView, setContestView] = useState<ContestView | null>(null)
  /** An unassisted entry. Everything below takes what was read from here, so nothing of it shows. */
  const hideCopy = contestView?.unassisted === true && mode === "live"
  const analysis = useMemo(() => (hideCopy ? withoutCopy(heardAnalysis) : heardAnalysis), [heardAnalysis, hideCopy])
  const [statusNote, setStatusNote] = useState({ text: "Drop a recording to copy it offline.", at: 0 })
  const status = statusNote.text
  /** Show a message on the status line. A repeat of the same message shows it again. */
  const setStatus = useCallback((next: string | ((old: string) => string)) => {
    setStatusNote((old) => {
      if (typeof next === "function") {
        const text = next(old.text)
        return text === old.text ? old : { text, at: Date.now() }
      }
      return { text: next, at: Date.now() }
    })
  }, [])
  useWindowPicture("fathomcw", windowPicture, setStatus)
  const [error, setError] = useState("")
  /** The listener's running summary. Messages in `status` show over it for a few seconds. */
  const [summary, setSummary] = useState("")
  /** The open recording's summary, shown in Recording mode in place of the listener's. */
  const [recordingSummary, setRecordingSummary] = useState("")
  // The message the hold timer last expired. A new message is fresh until its own timer runs out.
  const [staleNote, setStaleNote] = useState<typeof statusNote | null>(null)
  const statusFresh = staleNote !== statusNote
  useEffect(() => {
    const id = window.setTimeout(() => setStaleNote(statusNote), STATUS_HOLD_MS)
    return () => window.clearTimeout(id)
  }, [statusNote])
  /** A listener served this page and has stopped answering. */
  const [listenerOffline, setListenerOffline] = useState(false)
  /** The listener's /api/health, polled while a listener serves this page. */
  const [listenerHealth, setListenerHealth] = useState<ListenerHealth | null>(null)
  /** The operator lets this device send CW from the page. */
  const [maySend, setMaySend] = useState(false)
  const listenerHealthRef = useRef(listenerHealth)
  useSyncRef(listenerHealthRef, listenerHealth)
  const [busy, setBusy] = useState(false)
  const [progress, setProgress] = useState(0)
  const [fileName, setFileName] = useState("")
  /** The open recording's format and tags, for the file-info view. */
  const [fileInfo, setFileInfo] = useState<(WavInfo & { name: string; bytes: number }) | null>(null)
  const [showFileInfo, setShowFileInfo] = useState(false)
  const [loopPlay, setLoopPlay] = useState(false)
  const loopRef = useRef(loopPlay)
  useSyncRef(loopRef, loopPlay)
  /** The last recording saved this session, to open again with Play last. */
  const lastRecordingRef = useRef<File | null>(null)
  const [hasLastRecording, setHasLastRecording] = useState(false)
  /** The recordings of all Fathom apps are shown. */
  const [listOpen, setListOpen] = useState(false)
  const [space, setSpaceNow] = useState(() => PANELS.read(localStorage))
  const setSpace = (next: typeof space) => {
    PANELS.save(localStorage, next)
    setSpaceNow(next)
  }
  const [live, setLive] = useState(false)
  const [resolved, setResolved] = useState({ sideband: "cw", dial: "carrier" })
  const [inputLost, setInputLost] = useState<string | null>(null)
  const [browserDevice, setBrowserDevice] = useState(() => localStorage.getItem(AUDIO_INPUT_KEY) ?? "")
  const [browserInputs, setBrowserInputs] = useState<{ id: string; label: string }[]>([])
  /** Rate for a card the desktop shell opens itself; the browser picks its own. */
  const [nativeRate, setNativeRate] = useState(savedNativeRate)
  const nativeRateRef = useRef(nativeRate)
  useSyncRef(nativeRateRef, nativeRate)
  const [serverDevice, setServerDevice] = useState("")
  const [serverInputs, setServerInputs] = useState<string[]>([])
  const [rig, setRig] = useState<RigSnapshot | null>(null)
  const [ritHz, setRitHz] = useState(0)
  const [ritDraft, setRitDraft] = useState<string | null>(null)
  const nudgeRef = useRef<{ khz: number; at: number } | null>(null)
  const [waterfall, setWaterfall] = useState(savedWaterfall)
  const [copyRows, setCopyRows] = useState<CopyEntry[]>([])
  const [copyPaused, setCopyPaused] = useState(false)
  const [deletedCopy, setDeletedCopy] = useState<DeletedRow[]>([])
  /** The signal under the pointer, in the text, the spots or on the waterfall. All three show it. */
  const [linkedRf, setLinkedRf] = useState<number | null>(null)
  const [spotRows, setSpotRows] = useState<TrackedSpot[]>([])
  const [spotQuery, setSpotQuery] = useState<SpotQuery>(DEFAULT_SPOT_QUERY)
  /** The spot row that Tab lands on (roving tabindex). */
  const [spotRowFocus, setSpotRowFocus] = useState(0)
  /** On narrow screens the copy cards fold away so the spot list has room. */
  const [copyNarrowOpen, setCopyNarrowOpen] = useState(false)
  const [spotTtlMin, setSpotTtlMin] = useState(30)
  const [settingsOpen, setSettingsOpen] = useState(false)
  /** A newer version that the desktop app found. */
  const [newer, setNewer] = useState<string | null>(null)
  useEffect(() => onNewer(setNewer), [])
  /** The station being followed, by RF so it survives a retune. */
  const [talkOpen, setTalkOpen] = useState(false)
  const [selectedRf, setSelectedRf] = useState<number | null>(null)
  const [occupied, setOccupied] = useState<{ lowHz: number; highHz: number } | null>(null)
  const [listening, setListening] = useState(false)
  // Live Listen: one slice of the band, kept at an RF frequency so it stays put
  // when the radio moves. Attached, it rides along with the followed station;
  // dragging it lets go.
  const [sliceRf, setSliceRf] = useState<number | null>(null)
  const [sliceAttached, setSliceAttached] = useState(false)
  /** Read by the capture callbacks: demodulate only while this is on. */
  const sliceOnRef = useRef(false)
  /** Why Listen cannot play the running input, when it cannot. */
  const [listenBlocked, setListenBlocked] = useState("")
  // Playback of the recording copied offline.
  const [player, setPlayer] = useState<RecordingPlayer | null>(null)
  const [playing, setPlaying] = useState(false)
  const [playSec, setPlaySec] = useState(0)
  const [monitorPrefs, setMonitorPrefs] = useState(savedMonitor)
  /** Bumped when a capture starts, so the monitor effect applies to the new chain. */
  const [monitorTick, setMonitorTick] = useState(0)
  const [inputFormat, setInputFormat] = useState(savedInputFormat)
  const inputFormatRef = useRef(inputFormat)
  useSyncRef(inputFormatRef, inputFormat)
  const recorderRef = useRef<Recorder | null>(null)
  /** The last minutes of the live input, for Copy again. */
  const recentRef = useRef<RecentAudio | null>(null)
  const [recentOpen, setRecentOpen] = useState(false)
  const [keepMinutes, setKeepMinutes] = useState(() => readKeep(savedText(RECENT_KEY)))
  const keepRef = useRef(keepMinutes)
  useSyncRef(keepRef, keepMinutes)
  const [recordSeconds, setRecordSeconds] = useState<number | null>(null)
  const [spotFeed, setSpotFeed] = useState<SpotFeedStatus | null>(null)
  const [spotCall, setSpotCall] = useState("")
  // The desktop port's address and a new password, as typed. "" password keeps the current one.
  const [portAddress, setPortAddress] = useState("")
  const [portPassword, setPortPassword] = useState("")
  const [portError, setPortError] = useState("")
  const [listenerTelnet, setListenerTelnet] = useState<ListenerTelnet | null>(null)
  const [spotCallError, setSpotCallError] = useState("")
  // PSK Reporter: off unless the operator turns it on.
  const [pskSettings, setPskSettings] = useState<PskSettings>(() => {
    try {
      return readPskSettings(localStorage.getItem(PSK_KEY))
    } catch {
      return readPskSettings(null)
    }
  })
  const [pskStatus, setPskStatus] = useState<PskStatus | null>(null)
  const [pskError, setPskError] = useState("")
  /** The desktop app is kept off the internet. */
  const [offline, setOfflineNow] = useState(false)
  const [offlineError, setOfflineError] = useState("")
  const [folderError, setFolderError] = useState("")
  const showFolder = (kept: "settings" | "log") => void openFolder(kept).then(() => setFolderError(""), (why) => setFolderError(`The folder was not opened: ${String(why)}`))
  useEffect(() => void readOffline().then(setOfflineNow, () => {}), [])
  async function changeOffline(off: boolean) {
    setOfflineError("")
    try {
      await setOffline(off)
    } catch (err) {
      setOfflineError(err instanceof Error ? err.message : String(err))
    }
    // The shell may have gone off without being able to keep it.
    setOfflineNow(await readOffline().catch(() => off))
  }
  const shell = hasTauri()
  const catConnected = rig?.state === "connected"
  const waterfallRef = useRef<HTMLCanvasElement>(null)
  const waterfallGlRef = useRef<HTMLCanvasElement>(null)
  const spectrumRef = useRef<HTMLCanvasElement>(null)
  const splitDrag = useRef<{ y: number; height: number } | null>(null)
  /** Where the last press on the waterfall or spectrum started, to tell a drag from a click. */
  const pointerDownAt = useRef<{ x: number; y: number } | null>(null)
  const passbandUpAt = useRef(-Infinity)
  const fileRef = useRef<HTMLInputElement>(null)
  const masterRef = useRef<HTMLInputElement>(null)
  const requestRef = useRef(0)
  const tuneRef = useRef({ pitchHz, sideband, dialReference, dialKhz })
  const captureRef = useRef<LiveCapture | null>(null)
  /** The open capture's sample rate, for rendering. 0 with no capture. */
  const [captureRate, setCaptureRate] = useState(0)
  const listenerRef = useRef(false)
  // A recording open in Recording mode keeps its own dial label.
  const recordingOpenRef = useRef(false)
  // The station-label strip's width, px, so labels that would overlap are stacked or left out.
  const [labelsWidth, setLabelsWidth] = useState(800)
  const labelsObserver = useRef<ResizeObserver | null>(null)
  const labelsRef = useCallback((element: HTMLDivElement | null) => {
    labelsObserver.current?.disconnect()
    labelsObserver.current = null
    if (!element || typeof ResizeObserver === "undefined") return
    const observer = new ResizeObserver(([entry]) => {
      const width = Math.round(entry?.contentRect.width ?? 0)
      if (width > 0) setLabelsWidth(width)
    })
    observer.observe(element)
    labelsObserver.current = observer
  }, [])
  useSyncRef(listenerRef, listener)
  const wantLiveRef = useRef(false)
  const lostDeviceRef = useRef<string | null>(null)
  const captureGen = useRef(0)
  const reopeningRef = useRef(false)
  const browserInputsRef = useRef<{ id: string; label: string }[]>([])
  /** The shell's own cards. Null until first listed; empty in a plain browser or when the shell has none. */
  const nativeInputsRef = useRef<NativeInput[] | null>(null)
  const [nativeInputs, setNativeInputs] = useState<NativeInput[]>([])
  const startMicRef = useRef<(deviceId: string) => Promise<void>>(async () => {})
  const stopMicRef = useRef<() => void>(() => {})
  const micLive = useRef(false)
  useSyncRef(micLive, live)
  const followServer = useRef(savedPrefs().startMode !== "offline")
  const ringRef = useRef(new ColumnRing())
  const [occupancy] = useState(() => new Occupancy())
  const otherBands = useRef(new BandPictures())
  const viewRef = useRef(waterfall)
  useSyncRef(viewRef, waterfall)
  const hiddenSpots = useRef(new Set<string>())
  /** The rows "Clear spots" removed, kept a short while for Undo. */
  const [clearedSpots, setClearedSpots] = useState<TrackedSpot[] | null>(null)
  // State that follows the mode, adjusted while rendering so no frame shows it
  // out of step. Unset at first, so it also runs on the first render. The mic
  // and the hidden-spot set are outside React and are reset in effects below.
  const [modeSeen, setModeSeen] = useState<{ mode: Mode | null; listener: boolean | null }>({ mode: null, listener: null })
  if (modeSeen.mode !== mode || modeSeen.listener !== listener) {
    setModeSeen({ mode, listener })
    // The page's own input runs only in Live mode with no listener serving it.
    if (mode !== "live" || listener) setLive(false)
    if (modeSeen.mode !== mode) {
      // A recording's spots and the live band's are separate lists: switching
      // between Offline and Live starts the list over.
      setSpotRows([])
      setClearedSpots(null)
      // A recording plays only in Offline mode.
      if (mode !== "offline") setPlayer(null)
      setPrefs((old) => (old.lastMode === mode ? old : { ...old, lastMode: mode }))
    }
  }
  useEffect(() => {
    if (!clearedSpots) return
    const id = window.setTimeout(() => setClearedSpots(null), 15_000)
    return () => window.clearTimeout(id)
  }, [clearedSpots])
  // What the waterfall shows: the saved view, fitted to the receiver's passband.
  const shownView: WaterfallView = { ...waterfall, band: waterfall.fit ? occupied : null }
  const viewStamp = JSON.stringify(shownView)
  const [userPalettes, setUserPalettes] = useState<Palette[]>(() => {
    try {
      return readUserPalettes(localStorage.getItem(PALETTES_KEY))
    } catch {
      return []
    }
  })
  const palette = findPalette(waterfall.palette, userPalettes)
  const paletteKey = `${palette.id}|${palette.colors.join(",")}`
  const paletteLut = useMemo(() => paletteWords(palette.colors), [paletteKey]) // eslint-disable-line react-hooks/exhaustive-deps
  const [paletteError, setPaletteError] = useState("")
  /** The noise level the auto range follows, shown in Settings. */
  const [noiseShown, setNoiseShown] = useState<number | null>(null)

  // The sideband and dial reference in use, "auto" worked out.
  const inUse = effectiveTune(sideband, dialReference, resolved)
  // Live workers start with the tune in use.
  useSyncRef(tuneRef, { pitchHz, sideband: inUse.sideband, dialReference: inUse.dialReference, dialKhz })
  function tuneFor(iq: boolean): TuneSettings {
    return { pitchHz, sideband: inUse.sideband, dialReference: inUse.dialReference, iq }
  }

  // Which way RF moves as the audio offset rises. The waterfall needs it to
  // slide its history the right way after a retune.
  const rfSign = (() => {
    try {
      const probe = tuneFor(recordingIsIq(analysis))
      return rfHz(10_000_000, 1000, probe) >= rfHz(10_000_000, 0, probe) ? 1 : -1
    } catch {
      // The decoder is still loading. The ref keeps the last answer.
      return null
    }
  })()
  const rfSignRef = useRef(1)
  useLayoutEffect(() => {
    if (rfSign !== null) rfSignRef.current = rfSign
  })

  const show = useCallback((next: Analysis, note: string) => {
    setAnalysis(next)
    setDialKhz(next.dialKhz || dialKhz)
    setStatus(note)
    setError("")
  }, [dialKhz, setStatus])

  useEffect(() => {
    let cancelled = false
    let socket: WebSocket | null = null
    void startDecoder().catch((err: unknown) => {
      setError(err instanceof Error ? err.message : "The decoder failed to load.")
    })
    // A page served by a listener keeps its WebSocket open, and reconnects
    // with backoff when the listener stops or restarts.
    let everConnected = false
    let attempt = 0
    let retry: number | undefined
    const reconnect = () => {
      if (cancelled || retry !== undefined) return
      setListenerOffline(true)
      setListenerLink("offline")
      // The radio's state is unknown until the listener answers again.
      setRig((current) => (current ? { ...current, state: "unknown" } : current))
      const delay = Math.min(LISTENER_RETRY_MAX_MS, 1000 * 2 ** Math.min(attempt, 4))
      attempt += 1
      retry = window.setTimeout(() => {
        retry = undefined
        void connect()
      }, delay)
    }
    const connect = async () => {
      try {
        const session = await fetch("/api/session")
        if (cancelled) return
        if (!session.ok) {
          if (everConnected) reconnect()
          return
        }
        const type = session.headers.get("content-type") ?? ""
        if (!type.includes("json")) return
        const body = (await session.json()) as {
          source?: string
          audioDevice?: string
          dialKhz?: number
          tune?: { pitchHz?: number; sideband?: string; dial?: string }
          tunePreference?: { pitchHz?: number; sideband?: string; dialReference?: string }
          quality?: { copies?: number }
          spotter?: string
        }
        const preference = body.tunePreference
        if (preference?.pitchHz) setPitchHz(preference.pitchHz)
        else if (body.tune?.pitchHz) setPitchHz(body.tune.pitchHz)
        if (preference?.sideband) setSideband(preference.sideband)
        else if (body.tune?.sideband) setSideband(body.tune.sideband)
        if (preference?.dialReference) setDialReference(preference.dialReference)
        else if (body.tune?.dial === "carrier" || body.tune?.dial === "suppressed") setDialReference(body.tune.dial)
        if (body.tune?.sideband) {
          setResolved((current) => ({ ...current, sideband: body.tune?.sideband || current.sideband }))
        }
        if (body.tune?.dial === "carrier" || body.tune?.dial === "suppressed") {
          setResolved((current) => ({ ...current, dial: body.tune?.dial || current.dial }))
        }
        if (body.quality?.copies) setCopies(body.quality.copies)
        if (typeof body.dialKhz === "number") setDialKhz(body.dialKhz)
        setServerDevice(body.audioDevice ?? "")
        setServerSource(body.source ?? "")
        setServerCall(body.spotter ?? "")
        setListener(true)
        setStatus(
          everConnected
            ? "Listener connected again."
            : "Connected to the listener. Click a trace or a call to follow it, and press ? for the keys.",
        )
        void loadServerInputs()
        if (cancelled) return
        const proto = location.protocol === "https:" ? "wss:" : "ws:"
        const opened = new WebSocket(`${proto}//${location.host}/ws`)
        socket = opened
        everConnected = true
        opened.onopen = () => {
          attempt = 0
          setListenerOffline(false)
          setListenerLink("online")
        }
        // A failed socket fires error then close; close alone covers both.
        opened.onclose = () => {
          if (socket === opened) socket = null
          reconnect()
        }
        opened.onmessage = (event) => {
          if (micLive.current || !followServer.current) return
          let message: LiveMessage
          try {
            message = JSON.parse(String(event.data)) as LiveMessage
          } catch {
            return
          }
          if (message.tune?.sideband || message.tune?.dial) {
            setResolved((current) => ({
              sideband: message.tune?.sideband || current.sideband,
              dial: message.tune?.dial === "carrier" || message.tune?.dial === "suppressed" ? message.tune.dial : current.dial,
            }))
          }
          if (message.type === "source") {
            setServerStalled(message.sourceState === "stalled")
            return
          }
          if (message.type === "hello") {
            setServerStalled(message.sourceState === "stalled")
            if (typeof message.dialKhz === "number") setDialKhz(message.dialKhz)
            const source = message.source ?? body.source ?? "server"
            setServerSource(source)
            if (source && source !== "idle") {
              setMode("live")
              setSummary(`Live · ${describeSource(source)}`)
            }
            return
          }
          if (message.type === "analysis" && message.analysis?.spectrogram) {
            setAnalysis(message.analysis)
            setDialKhz(message.analysis.dialKhz || body.dialKhz || 0)
            setMode("live")
            setSummary(`Live · ${describeSource(message.source ?? body.source ?? "server")}`)
            return
          }
          if (message.type === "band") {
            otherBands.current.add(message.band, Date.now())
            return
          }
          const update = message.type === "update" ? message.update : undefined
          if (!update?.bins) return
          const source = message.source ?? body.source ?? "server"
          setAnalysis((current) => {
            const bins = update.bins ?? 1
            const extra = (update.columns ?? []).flatMap((column) => column.db)
            const sameGrid = current?.spectrogram.bins === bins && current.spectrogram.binHz === (update.binHz ?? 1)
            return foldSpectrum(
              ringRef.current,
              current,
              extra,
              bins,
              update.binHz ?? 1,
              update.freqMinHz ?? 0,
              update.sampleRate ?? current?.sampleRate ?? 0,
              update.dialKhz ?? current?.dialKhz ?? 0,
              current?.spectrogram.hop ?? 0,
              update.channels ?? [],
              update.spots ?? [],
              viewRef.current,
              !sameGrid,
              rfSignRef.current,
              followsRadioRef.current,
              typeof update.dbMin === "number" && typeof update.dbMax === "number" ? [update.dbMin, update.dbMax] : undefined,
            )
          })
          if (typeof update.dialKhz === "number") setDialKhz(update.dialKhz)
          const signals = update.channels?.length ?? 0
          setMode("live")
          // The receiver line has its own slot, so it never hides a message or an error.
          setSummary(`Live · ${describeSource(source, update.sampleRate)} · ${signals} signal${signals === 1 ? "" : "s"}`)
        }
      } catch {
        // Opened from the dev server, with no listener behind it; or the
        // listener went away between tries.
        if (everConnected) reconnect()
      }
    }
    void connect()
    return () => {
      cancelled = true
      window.clearTimeout(retry)
      const open = socket
      socket = null
      if (open) {
        open.onclose = null
        open.close()
      }
    }
  }, [setStatus])

  // "Dial set to …" from a band button or bookmark names a dial. Once the
  // dial moves (typed, or a radio connects), that line would be stale.
  const [dialSeen, setDialSeen] = useState<{ dialKhz: number; catConnected: boolean } | null>(null)
  if (dialSeen?.dialKhz !== dialKhz || dialSeen.catConnected !== catConnected) {
    setDialSeen({ dialKhz, catConnected })
    setStatus((old) => {
      if (!old.startsWith(DIAL_SET)) return old
      const named = Number.parseFloat(old.slice(DIAL_SET.length))
      if (Math.abs(named - dialKhz) < 0.05) return old
      return catConnected ? `The radio is on ${dialKhz.toFixed(3)} kHz.` : `${DIAL_SET}${dialKhz.toFixed(1)} kHz. Tune your radio there too.`
    })
  }

  useEffect(() => {
    if (!listener) return
    void publishTune({ pitchHz, sideband, dialReference, iq: false })
  }, [listener, pitchHz, sideband, dialReference])

  // The desktop app's spot port tunes the radio for SKIMMER/QSY from a logger.
  // "Auto" goes as is: the shell reads the radio's mode at the moment of the QSY.
  useEffect(() => {
    if (listener) return
    void setSpotTune({ pitchHz, sideband, dialReference, transverterKhz, ppm })
  }, [listener, pitchHz, sideband, dialReference, transverterKhz, ppm])

  useEffect(() => {
    try {
      const previous = readSettings(localStorage.getItem(SETTINGS_KEY))
      // While CAT is connected the dial on screen is the rig's, not this saved value.
      const savedDial = catConnected ? previous.dialKhz : dialKhz
      localStorage.setItem(
        SETTINGS_KEY,
        writeSettings({ dialKhz: savedDial, pitchHz, sideband, dialReference, copies, noiseBlanker, iqBalance, transverterKhz, ppm, pitchFromRadio }),
      )
    } catch {
      // Private mode can reject storage. The page still works for this visit.
    }
  }, [dialKhz, pitchHz, sideband, dialReference, copies, noiseBlanker, iqBalance, transverterKhz, ppm, catConnected, pitchFromRadio])

  /** What the live decoder did since the input started, for Diagnostics and SKIMMER/SETT. */
  const decodeStats = useRef<LiveCounters>({ heard: 0, shown: 0, chars: 0, unconfirmed: 0, levelDbfs: null, lengths: new Map() })
  // Live decode counters: to the shell for SKIMMER/SETT, and to Diagnostics.
  const [diagText, setDiagText] = useState("")
  const [diagCopied, setDiagCopied] = useState(false)
  const diagnosticsOpen = settingsOpen && settingsTab === "diagnostics"
  useEffect(() => {
    if (!live && !diagnosticsOpen) return
    const tick = async () => {
      const counters = decodeStats.current
      if (shell && live) {
        void reportDecodeStats({
          heard: counters.heard,
          shown: counters.shown,
          chars: counters.chars,
          unconfirmed: counters.unconfirmed,
          levelDbfs: counters.levelDbfs,
          squelchDb: liveSquelchRef.current,
        })
      }
      if (!diagnosticsOpen) return
      const shellPart = shell ? await readDiagnostics() : null
      setDiagText(
        diagnosticsText(
          {
            live,
            input: browserInputs.find((input) => input.id === browserDevice)?.label ?? "",
            sampleRate: analysis?.sampleRate || null,
            squelchDb: liveSquelchRef.current,
            sensitivity,
            ...(inputFormatRef.current.iq ? { iqBalance: iqBalanceRef.current } : {}),
            pitchHz,
            sideband: inUse.sideband,
            dialReference: inUse.dialReference,
            dialKhz,
            maxFps: prefs.maxFps,
            renderer: rendererStatus(waterfallRef.current),
            counters: live ? counters : null,
          },
          shellPart,
          new Date(),
          listenerRef.current && !live ? listenerHealthRef.current : undefined,
        ),
      )
    }
    void tick()
    const id = window.setInterval(() => void tick(), diagnosticsOpen ? 2000 : 5000)
    return () => window.clearInterval(id)
    // The text is rebuilt on each tick; these pick when it runs.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [live, diagnosticsOpen, shell, browserDevice, sensitivity, pitchHz, inUse.sideband, inUse.dialReference, dialKhz, prefs.maxFps])

  // The radio's own CW pitch, read over CAT, is the pitch unless the operator typed one.
  const radioPitchHz = !listener && rig?.state === "connected" && typeof rig.cwPitchHz === "number" ? rig.cwPitchHz : null
  const [radioPitchSeen, setRadioPitchSeen] = useState<{ on: boolean; hz: number | null } | null>(null)
  if (radioPitchSeen?.on !== pitchFromRadio || radioPitchSeen.hz !== radioPitchHz) {
    setRadioPitchSeen({ on: pitchFromRadio, hz: radioPitchHz })
    if (pitchFromRadio && radioPitchHz !== null) setPitchHz(radioPitchHz)
  }

  const refreshBrowserInputs = useCallback(async (): Promise<AudioInput[]> => {
    const media = navigator.mediaDevices
    // The desktop window reads cards natively on every system. The webview's
    // own input is only listed when the shell offers none.
    const native = hasTauri() ? await listNativeInputs() : []
    nativeInputsRef.current = native
    setNativeInputs(native)
    if (!media?.enumerateDevices && !native.length) return []
    const found: AudioInput[] = native.length
      ? native
      : media?.enumerateDevices
        ? (await media.enumerateDevices())
            .filter((device) => device.kind === "audioinput")
            .map((device) => ({ deviceId: device.deviceId, label: device.label }))
        : []
    const saved = localStorage.getItem(AUDIO_INPUT_KEY)
    // A browser input saved before the shell read cards itself falls to the system default.
    const chosen = rememberedDevice(saved, found) || defaultNativeInput(native)
    const listed = found.some((device) => device.deviceId)
    const inputs = found
      .filter((device) => device.deviceId)
      .map((device, index) => ({ id: device.deviceId, label: deviceLabel(device, index) }))
    browserInputsRef.current = inputs
    setBrowserInputs(inputs)
    if (listenerRef.current) return found
    setBrowserDevice((current) => {
      if (!listed) return current || chosen
      if (lostDeviceRef.current !== null) return current
      return found.some((device) => device.deviceId === current) ? current : chosen
    })
    return found
  }, [])

  useEffect(() => {
    if (listener) return
    const media = navigator.mediaDevices
    if (!media?.addEventListener) return
    // A device change may bring back a lost input, which reopens it.
    const refresh = (reopen: boolean) => {
      void (async () => {
        const found = await refreshBrowserInputs()
        if (!reopen) return
        const wanted = lostDeviceRef.current
        if (wanted === null || !wantLiveRef.current || reopeningRef.current) return
        if (!deviceCameBack(wanted, found)) return
        reopeningRef.current = true
        try {
          await startMicRef.current(wanted)
        } catch (err) {
          setInputLost(inputName(wanted))
          setError(err instanceof Error ? err.message : "That input did not come back.")
          setStatus("Input lost. Waiting for it to come back.")
        } finally {
          reopeningRef.current = false
        }
      })()
    }
    const onDeviceChange = () => refresh(true)
    media.addEventListener("devicechange", onDeviceChange)
    refresh(false)
    return () => media.removeEventListener("devicechange", onDeviceChange)
  }, [listener, refreshBrowserInputs, setStatus])

  useEffect(() => {
    if (mode === "live" && !listener) return
    stopMicRef.current()
  }, [mode, listener])

  useEffect(() => {
    if (!listener && !shell) return
    let stop = false
    let busy = false
    const tick = async () => {
      // A down radio can hold this call for seconds. Never stack those waits.
      if (busy) return
      busy = true
      try {
        const next = await readRig()
        if (stop) return
        if (!next) {
          // A listener that stops answering says nothing about the radio.
          if (listenerRef.current) setRig((current) => (current && current.state !== "unknown" ? { ...current, state: "unknown" } : current))
          return
        }
        setRig(next)
        if (next.state === "connected" && typeof next.frequencyHz === "number") {
          // A listener applies its own corrections; the desktop app's CAT dial gets ours.
          const air = listenerRef.current ? next.frequencyHz : airHz(next.frequencyHz, dialMapRef.current)
          if (!recordingOpenRef.current) setDialKhz(Number((air / 1000).toFixed(3)))
          // The desktop app's "Auto" follows the radio's mode, as the listener's does.
          if (!listenerRef.current) {
            const auto = autoTune(next.mode)
            setResolved((current) => (current.sideband === auto.sideband && current.dial === auto.dial ? current : auto))
          }
        }
      } finally {
        busy = false
      }
    }
    void tick()
    // Read the dial often. Audio heard after a QSY is decoded against the old
    // dial until this notices the change.
    const id = window.setInterval(() => void tick(), RIG_POLL_MS)
    return () => {
      stop = true
      window.clearInterval(id)
    }
  }, [listener, shell])

  // A listener reports its input and decoder at /api/health: poll it for the
  // stopped-input banner and Settings → Diagnostics.
  useEffect(() => {
    if (!listener || listenerOffline) return
    let stop = false
    const tick = async () => {
      const health = await readListenerHealth(apiToken())
      if (stop) return
      setListenerHealth(health)
      // One lost answer must not close the panel.
      if (health) setMaySend(health.maySend === true)
    }
    void tick()
    const id = window.setInterval(() => void tick(), HEALTH_POLL_MS)
    return () => {
      stop = true
      window.clearInterval(id)
    }
  }, [listener, listenerOffline])
  const listenerInputProblem = listener && !listenerOffline ? inputProblem(listenerHealth) : null
  const bandList = listener && !listenerOffline && !live ? bandChoices(listenerHealth) : []
  const overloaded = listener && !listenerOffline && !live ? overloadBanner(listenerHealth) : null
  // While the listener's input is stalled the live summary says so, not the last signal count.
  const liveNoAudio = listener && !listenerOffline && (serverStalled || listenerInputProblem) ? noAudioSummary(listenerHealth, serverSource) : ""

  useEffect(() => {
    try {
      localStorage.setItem(WATERFALL_KEY, writeWaterfall(waterfall))
    } catch {
      // Private mode can reject storage. The view still applies this visit.
    }
  }, [waterfall])


  // The handler is rebuilt every render (keyRef below), so it always sees the
  // current station, band and radio.
  const keyRef = useRef<(event: KeyboardEvent) => void>(() => {})
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => keyRef.current(event)
    window.addEventListener("keydown", onKey)
    return () => window.removeEventListener("keydown", onKey)
  }, [])

  const livePending = useRef<LiveUpdate[]>([])
  // Peak SNR of the Listen slice, one point a second, for the SNR chart.
  const [snrHistory] = useState(() => new SnrHistory())
  const [snrVersion, setSnrVersion] = useState(0)
  const snrBandRef = useRef<{ low: number; high: number } | null>(null)
  /** The newest waterfall grid from the spectrum role. */
  const spectrumGrid = useRef<LiveUpdate | null>(null)
  const liveFrame = useRef(0)
  /** When queued live updates were last applied, for the frame cap. */
  const liveApplied = useRef(0)
  /** Tell the live workers, and the desktop shell's decoder where that is used. */
  function tellLive(msg: LiveIn) {
    for (const worker of captureRef.current?.workers ?? []) worker.postMessage(msg)
    captureRef.current?.native?.tell(msg)
  }
  const maxFpsRef = useRef(prefs.maxFps)
  useSyncRef(maxFpsRef, prefs.maxFps)
  useEffect(() => {
    const msg: LiveIn = { kind: "pace", maxFps: prefs.maxFps }
    tellLive(msg)
  }, [prefs.maxFps])
  useEffect(() => {
    const msg: LiveIn = {
      kind: "tune",
      tune: { dialKhz, pitchHz, sideband: inUse.sideband, dialReference: inUse.dialReference, followsRadio: catConnected },
    }
    tellLive(msg)
  }, [dialKhz, pitchHz, inUse.sideband, inUse.dialReference, catConnected])
  // Only a real radio move slides the waterfall. A typed dial correction
  // relabels the scale and leaves the traces where they are.
  const followsRadioRef = useRef(false)
  useSyncRef(followsRadioRef, catConnected || listener)
  useEffect(() => {
    const msg: LiveIn = { kind: "sensitivity", value: sensitivity }
    tellLive(msg)
  }, [sensitivity])
  // The waterfall's FFT: size, window and line rate. Only the picture changes.
  const displayKey = `${waterfall.fftSize}|${waterfall.fftWindow}|${waterfall.rate}|${waterfall.displayNr}|${waterfall.hideClicks}`
  useEffect(() => {
    const msg: LiveIn = { kind: "display", display: displayOf(viewRef.current) }
    tellLive(msg)
  }, [displayKey])
  useEffect(() => {
    const msg: LiveIn = { kind: "blanker", level: noiseBlanker }
    tellLive(msg)
  }, [noiseBlanker])
  useEffect(() => {
    const msg: LiveIn = { kind: "iqBalance", on: iqBalance }
    tellLive(msg)
  }, [iqBalance])
  const liveChannels = useRef<Analysis["channels"]>([])
  const squelchState = useRef<SquelchState>(new Map())
  const liveSquelchRef = useRef(prefs.liveSquelchDb)
  useSyncRef(liveSquelchRef, prefs.liveSquelchDb)
  function noteDecode(heard: number, shown: Analysis["channels"], levelDbfs: number | undefined) {
    countDecode(decodeStats.current, heard, shown, levelDbfs)
  }
  const [bandLowHz, setBandLowHz] = useState(() => readBand().low)
  const [bandHighHz, setBandHighHz] = useState(() => readBand().high)
  const bandRef = useRef({ low: bandLowHz, high: bandHighHz })
  useSyncRef(bandRef, { low: bandLowHz, high: bandHighHz })
  useEffect(() => {
    try {
      localStorage.setItem(BAND_KEY, JSON.stringify({ low: bandLowHz, high: bandHighHz }))
    } catch {
      // storage unavailable: the band just isn't remembered
    }
    const msg: LiveIn = { kind: "band", low: bandLowHz, high: bandHighHz }
    tellLive(msg)
  }, [bandLowHz, bandHighHz])

  // The line at the top while the waterfall is scrolled back, or null for live.
  const [anchor, setAnchor] = useState<number | null>(null)
  const paintState = useRef({ analysis, waterfall: shownView, newestOnTop: mode === "live", anchor, paletteLut, paletteId: paletteKey, renderer: prefs.waterfallRenderer })
  useSyncRef(paintState, { analysis, waterfall: shownView, newestOnTop: mode === "live", anchor, paletteLut, paletteId: paletteKey, renderer: prefs.waterfallRenderer })
  const paintFrame = useRef(0)
  const [paintTick, setPaintTick] = useState(0)
  // What draws the waterfall now, for Settings and Diagnostics.
  const [renderer, setRenderer] = useState<RendererStatus | null>(null)
  const rendererShown = useRef(0)
  const rendererChanged = useRef(() => {
    setRenderer(rendererStatus(waterfallRef.current))
    setPaintTick((tick) => tick + 1)
  })
  const lastPaint = useRef(0)
  const paintTimer = useRef(0)
  useEffect(() => {
    return () => {
      if (paintFrame.current) window.cancelAnimationFrame(paintFrame.current)
      paintFrame.current = 0
      if (paintTimer.current) window.clearTimeout(paintTimer.current)
      paintTimer.current = 0
    }
  }, [])
  const maxFps = prefs.maxFps
  useEffect(() => {
    if (paintFrame.current || paintTimer.current) return
    // A frame cap for long unattended runs: hold the next paint until its turn.
    const wait = maxFps > 0 ? lastPaint.current + 1000 / maxFps - performance.now() : 0
    if (wait > 4) {
      paintTimer.current = window.setTimeout(() => {
        paintTimer.current = 0
        setPaintTick((tick) => tick + 1)
      }, wait)
      return
    }
    paintFrame.current = window.requestAnimationFrame(() => {
      paintFrame.current = 0
      lastPaint.current = performance.now()
      const canvas = waterfallRef.current
      const spectrum = spectrumRef.current
      const latest = paintState.current
      if (!latest.analysis || !canvas) return
      paintPassband(canvas, spectrum, latest.analysis, latest.analysis.channels, {
        view: latest.waterfall,
        newestOnTop: latest.newestOnTop,
        anchor: latest.anchor,
        palette: latest.paletteLut,
        paletteId: latest.paletteId,
        renderer: latest.renderer,
        glCanvas: waterfallGlRef.current,
        onRendererChange: rendererChanged.current,
      })
      const stamp = rendererStamp(canvas)
      if (stamp !== rendererShown.current) {
        rendererShown.current = stamp
        setRenderer(rendererStatus(canvas))
      }
    })
  }, [analysis, anchor, viewStamp, mode, paletteKey, prefs.showSpectrum, prefs.spectrumPx, paintTick, maxFps, prefs.waterfallRenderer])

  // Saved only once the user loads or removes one, so a stored list this
  // version cannot read in full is never overwritten just by opening the app.
  const palettesEdited = useRef(false)
  useEffect(() => {
    if (!palettesEdited.current) return
    try {
      localStorage.setItem(PALETTES_KEY, writeUserPalettes(userPalettes))
    } catch {
      // Storage unavailable: the palettes last this visit only.
    }
  }, [userPalettes])

  function addPalettes(text: string, name: string) {
    const { palettes, error } = parsePalettes(text, name || "My palette")
    if (!palettes.length) {
      setPaletteError(error ?? "No palette found in that file.")
      return
    }
    setPaletteError(error ?? "")
    const merged = mergePalettes(userPalettes, palettes)
    palettesEdited.current = true
    setUserPalettes(merged.palettes)
    setWaterfall((view) => ({ ...view, palette: merged.ids[0] }))
  }

  function removePalette(id: string) {
    palettesEdited.current = true
    setUserPalettes((current) => current.filter((old) => old.id !== id))
    setWaterfall((view) => (view.palette === id ? { ...view, palette: BUILT_IN_PALETTES[0].id } : view))
  }

  /** Turning the noise follower off keeps the picture as it is now. */
  function setAutoRange(on: boolean) {
    const noise = noiseLevel(waterfallRef.current)
    setWaterfall((view) => {
      if (on || noise === null) return { ...view, autoRange: on }
      const round = (db: number) => Math.round(db)
      return {
        ...view,
        autoRange: false,
        wfMinDb: round(noise + view.wfAutoMinDb),
        wfMaxDb: round(noise + view.wfAutoMaxDb),
        specMinDb: round(noise + view.specAutoMinDb),
        specMaxDb: round(noise + view.specAutoMaxDb),
      }
    })
  }

  // The noise the auto range follows, for the Settings readout.
  const waterfallSettingsOpen = settingsOpen && settingsTab === "waterfall"
  useEffect(() => {
    if (!waterfallSettingsOpen) return
    const read = () => setNoiseShown(noiseLevel(waterfallRef.current))
    read()
    const id = window.setInterval(read, 1000)
    return () => window.clearInterval(id)
  }, [waterfallSettingsOpen])

  // Measure the part of the spectrum the receiver fills. Only a real change
  // moves the view, so it does not twitch.
  const occupiedAt = useRef(0)
  useEffect(() => {
    if (!analysis) return
    const spec = analysis.spectrogram
    // Live: once a second is plenty, and it reads the newest rows only.
    const now = performance.now()
    if (spec.ring && now - occupiedAt.current < 1000) return
    occupiedAt.current = now
    const next = spec.ring
      ? occupiedBand(spec.ring.recent(120), spec.bins, Math.min(120, spec.ring.length), spec.binHz, spec.freqMinHz, spec.ring.recentRanges(120))
      : occupiedBand(spec.columns, spec.bins, spec.columnCount, spec.binHz, spec.freqMinHz, typeof spec.dbMin === "number" && typeof spec.dbMax === "number" ? [[spec.dbMin, spec.dbMax]] : undefined)
    setOccupied((current) =>
      current?.lowHz === next?.lowHz && current?.highHz === next?.highHz ? current : next,
    )
  }, [analysis])

  function watchCopy(name: string) {
    return (update: DecodeUpdate) => {
      if (update.analysis) {
      setAnalysis(update.analysis)
    }
      const fraction = update.totalSeconds > 0 ? Math.min(1, update.doneSeconds / update.totalSeconds) : 0.08
      setProgress(fraction)
      setStatus(copyStatus(name, update))
    }
  }

  async function loadServerInputs() {
    const response = await fetch("/api/devices")
    if (!response.ok) return
    const names = (await response.json()) as unknown
    if (Array.isArray(names) && names.every((name) => typeof name === "string")) setServerInputs(names)
  }

  async function takeMaster(file: File) {
    const text = await file.text()
    const calls = masterCallCount(text)
    if (calls === 0) {
      setMasterError(
        masterText
          ? `${file.name} has no callsigns, so it was not loaded. ${masterName} is still in use.`
          : `${file.name} has no callsigns, so it was not loaded. Load a MASTER.SCP list of active contest calls.`,
      )
      return
    }
    setMasterError("")
    setMasterText(text)
    setMasterName(file.name)
    setStatus(`Loaded ${file.name} (${calls.toLocaleString()} calls). Calls in that list confirm after one copy, and it is kept for next time.`)
  }

  async function takeFile(file: File) {
    followServer.current = false
    setMode("offline")
    // Each recording gets its own spot list.
    setSpotRows([])
    const token = ++requestRef.current
    setPlayer(null)
    setBusy(true)
    setProgress(0.04)
    setFileName(file.name)
    setError("")
    setStatus(`Reading ${file.name}`)
    const head = new Uint8Array(await file.slice(0, 65_536).arrayBuffer())
    const info = readWavInfo(head, file.size)
    setFileInfo(info ? { ...info, name: file.name, bytes: file.size } : null)
    setShowFileInfo(false)
    // A recording that names its dial (ours, or an SDR program's) or carries it in
    // its tags opens on that dial.
    const named = catConnected ? null : (dialFromTags(info) ?? dialFromName(file.name))
    if (named !== null) setDialKhz(named)
    try {
      const next = await decodeFile(
        file,
        rawRate,
        named ?? dialKhz,
        { pitchHz, sideband, dialReference, copies, masterCopies: 1, masterText, iqBalance },
        watchCopy(file.name),
        (audio) => {
          if (token === requestRef.current) setPlayer(new RecordingPlayer(audio))
        },
      )
      if (token !== requestRef.current) return
      const kind = isIqWavName(file.name) || isIqTagged(info) ? "I/Q WAV" : isRawName(file.name) ? "raw / IQ" : "audio"
      setProgress(1)
      const line = `Recording · ${file.name} · ${kind} · ${next.channels.length} signal${next.channels.length === 1 ? "" : "s"}`
      setRecordingSummary(line)
      show(next, line)
    } catch (err) {
      if (token !== requestRef.current || err instanceof DecodeCancelled) return
      setError(err instanceof Error ? err.message : "Could not decode that file.")
      setStatus("That file did not decode.")
    } finally {
      if (token === requestRef.current) setBusy(false)
    }
  }

  function inputName(deviceId: string) {
    return (
      browserInputsRef.current.find((device) => device.id === deviceId)?.label ||
      (deviceId ? "that input" : "the default microphone")
    )
  }

  /**
   * The input to open. In the desktop window a browser id (or none) left from
   * before means the shell's default card, so the webview's input is not used
   * while the shell can read the card itself.
   */
  async function resolveInput(deviceId: string): Promise<string> {
    if (!hasTauri() || isNativeInput(deviceId)) return deviceId
    if (nativeInputsRef.current === null) await refreshBrowserInputs()
    const native = nativeInputsRef.current ?? []
    if (!native.length) return deviceId
    return defaultNativeInput(native) || deviceId
  }

  function releaseCapture() {
    const current = captureRef.current
    captureRef.current = null
    recentRef.current = null
    setRecentOpen(false)
    setCaptureRate(0)
    setListenBlocked("")
    if (!current) return
    for (const worker of current.workers) {
      worker.postMessage({ kind: "stop" } satisfies LiveIn)
      worker.terminate()
    }
    if (liveFrame.current) {
      window.cancelAnimationFrame(liveFrame.current)
      window.clearTimeout(liveFrame.current)
    }
    liveFrame.current = 0
    livePending.current = []
    spectrumGrid.current = null
    finishRecording()
    current.native?.stop()
    if (current.tap) {
      current.tap.onmessage = null
      current.tap.close()
    }
    if (current.sliceTap) {
      current.sliceTap.onmessage = null
      current.sliceTap.close()
    }
    current.node?.disconnect()
    current.monitor?.dispose()
    current.source?.disconnect()
    for (const track of current.stream?.getTracks() ?? []) {
      track.onended = null
      track.stop()
    }
    if (current.context) void current.context.close()
  }

  function noteInputLost(deviceId: string) {
    lostDeviceRef.current = deviceId
    const label = inputName(deviceId)
    releaseCapture()
    setLive(false)
    setInputLost(label)
    setError("")
    tellStation("input", "problem", `The input ${label} was lost`)
    setStatus(`Input lost (${label}). Waiting for it to come back.`)
  }

  function stopMic() {
    captureGen.current += 1
    wantLiveRef.current = false
    lostDeviceRef.current = null
    setInputLost(null)
    releaseCapture()
  }

  /**
   * The waterfall and decode workers for one live input. `attach` hands each
   * worker's audio port to the source: the worklet, or the shell's capture.
   * `decoded` brings the copy instead, when the shell decodes.
   */
  function spawnLiveWorkers(sampleRate: number, iq: boolean, swap: boolean, attach: (port: MessagePort) => void, decoded?: MessagePort): Worker[] {
    // Two workers, each fed audio straight from the source:
    //  - "spectrum" makes waterfall columns and never blocks on decoding;
    //  - "decode" runs the slow callsign rescans (channels + spots), or takes
    //    them from the desktop shell.
    recentRef.current = new RecentAudio(sampleRate, iq, swap, keepRef.current)
    const { dialKhz: d, pitchHz: p, sideband: sb, dialReference: dr } = tuneRef.current
    liveChannels.current = []
    squelchState.current.clear()
    decodeStats.current = { heard: 0, shown: 0, chars: 0, unconfirmed: 0, levelDbfs: null, lengths: new Map() }
    const workers = (["spectrum", "decode"] as const).map((role) => {
      const worker = new Worker(new URL("./live.worker.ts", import.meta.url), { type: "module" })
      const native = role === "decode" ? decoded : undefined
      const pipe = new MessageChannel()
      if (!native) attach(pipe.port1)
      const port = native ?? pipe.port2
      worker.postMessage(
        {
          kind: "start",
          role,
          port,
          native: native !== undefined,
          sampleRate,
          tune: { dialKhz: d, pitchHz: p, sideband: sb, dialReference: dr },
          sensitivity: sensitivityRef.current,
          noiseBlanker: noiseBlankerRef.current,
          band: bandRef.current,
          masterText,
          copies,
          iq,
          swapIq: swap,
          iqBalance: iqBalanceRef.current,
          display: displayOf(viewRef.current),
          snrBand: snrBandRef.current,
          maxFps: maxFpsRef.current,
        } satisfies LiveIn,
        [port],
      )
      worker.onmessage = onLive
      return worker
    })
    function onLive(event: MessageEvent<LiveUpdate | LiveError>) {
      if (captureRef.current?.workers !== workers) return
      const msg = event.data
      if (msg.kind === "error") {
        setError(msg.message)
        return
      }
      if (msg.role === "spectrum" && msg.snr) snrHistory.push(msg.snr, Date.now())
      if (msg.role === "decode") {
        const { shown, heard } = squelchChannels(msg.channels, liveSquelchRef.current, squelchState.current)
        liveChannels.current = shown
        noteDecode(heard, shown, msg.levelDbfs)
        decodeStats.current.iq = msg.iq ?? null
        // The desktop app's telnet port. Repeats are dropped in the shell.
        decodeStats.current.unconfirmed += msg.spots.filter((spot) => !spot.confirmed).length
        if (shell) void publishSpots(keepSpotsRef.current(msg.spots))
      }
      const incoming: LiveUpdate = {
        ...msg,
        channels: liveChannels.current,
        spots: msg.role === "decode" ? msg.spots : [],
        columns: msg.role === "spectrum" ? msg.columns : new Uint8Array(0),
      }
      // Queue it, then apply everything queued once per animation frame.
      // The decode role's grid is the detector's, not the waterfall's.
      if (msg.role === "spectrum") spectrumGrid.current = incoming
      livePending.current.push(incoming)
      if (liveFrame.current) return
      // Under a frame cap the updates are gathered until the next frame is due.
      const cap = maxFpsRef.current
      const due = Math.max(0, liveApplied.current + 1000 / cap - performance.now())
      const schedule = (run: () => void) => (cap > 0 ? window.setTimeout(run, due) : window.requestAnimationFrame(run))
      liveFrame.current = schedule(() => {
        liveFrame.current = 0
        liveApplied.current = performance.now()
        const queued = livePending.current
        livePending.current = []
        const grid = spectrumGrid.current ?? queued[queued.length - 1]
        if (!queued.length || !grid) return
        setAnalysis((previous) => {
          let next = previous
          const spots = queued.flatMap((update) => update.spots)
          const rows = queued.filter((update) => update.role === "spectrum" && update.columns.length)
          for (const update of rows.length ? rows : [grid]) {
            const sameGrid = next?.spectrogram.bins === update.bins && next.spectrogram.binHz === update.binHz && next.spectrogram.ring === ringRef.current
            next = foldSpectrum(
              ringRef.current,
              next,
              update.role === "spectrum" ? update.columns : EMPTY_COLUMNS,
              update.bins,
              update.binHz,
              update.freqMinHz,
              update.sampleRate,
              update.dialKhz,
              0,
              liveChannels.current,
              [],
              viewRef.current,
              !sameGrid,
              rfSignRef.current,
              followsRadioRef.current,
              [update.dbMin, update.dbMax],
              update.role === "spectrum" ? update.noiseBiasDb ?? 0 : spectrumGrid.current?.noiseBiasDb ?? 0,
            )
          }
          return next ? { ...next, spots } : next
        })
      })
    }
    return workers
  }

  /** What the desktop shell's decoder starts with: the same as the live workers. */
  function decodeSettings(swapIq: boolean): NativeDecodeStart {
    const { dialKhz, pitchHz, sideband, dialReference } = tuneRef.current
    return {
      tune: { dialKhz, pitchHz, sideband, dialReference },
      sensitivity: sensitivityRef.current,
      noiseBlanker: noiseBlankerRef.current,
      band: bandRef.current,
      iqBalance: iqBalanceRef.current,
      swapIq,
    }
  }

  /** A card the desktop shell reads itself, past the webview's own capture. */
  async function startNative(deviceId: string, generation: number) {
    const { iq, swap } = inputFormatRef.current
    const ports: MessagePort[] = []
    let native: NativeCapture | null = null
    /** Listen's player and its slice: the slice's audio is made only while Listen is on. */
    let feed: MessagePort | null = null
    let slice: ListenSlice | null = null
    const onSamples = (frames: Float32Array) => {
      for (const port of ports) {
        const copy = frames.slice()
        port.postMessage(copy, [copy.buffer])
      }
      if (feed && slice && sliceOnRef.current) {
        const audio = slice.push(frames)
        if (audio.length) feed.postMessage(audio, [audio.buffer])
      }
      recentRef.current?.push(frames, tuneRef.current)
      const recorder = recorderRef.current
      if (recorder && !recorder.push(frames)) {
        finishRecording()
        setStatus("Recording stopped at the size limit and saved.")
      }
    }
    const onFault = (message: string) => {
      if (generation !== captureGen.current || !wantLiveRef.current) return
      if (!native || captureRef.current?.native !== native) return
      noteInputLost(deviceId)
      setError(message)
    }
    const card = nativeInputsRef.current?.find((input) => input.deviceId === deviceId)
    const rate = nativeRateFor(card, nativeRateRef.current)
    const onDropped = (frames: number) => {
      if (generation !== captureGen.current || !native || captureRef.current?.native !== native) return
      const seconds = frames / native.sampleRate
      setStatus(`Audio lost: ${seconds < 1 ? `${Math.round(seconds * 1000)} ms` : `${seconds.toFixed(1)} s`} since Start, because this computer fell behind. Copy may have gaps; a lower sample rate or frame rate helps.`)
    }
    native = await startNativeCapture(deviceId, rate, iq ? 2 : 1, onSamples, onFault, onDropped)
    if (generation !== captureGen.current || !wantLiveRef.current) {
      native.stop()
      return
    }
    const sampleRate = native.sampleRate
    // The shell decodes on several threads; the page has one for it.
    const decoded = new MessageChannel()
    const inShell = await native.decode(decodeSettings(swap), (update) => decoded.port1.postMessage(update))
    if (generation !== captureGen.current || !wantLiveRef.current) {
      native.stop()
      return
    }
    const workers = spawnLiveWorkers(sampleRate, iq, swap, (port) => ports.push(port), inShell ? decoded.port2 : undefined)
    const slicer = new ListenSlice(sampleRate, iq ? 2 : 1)
    const monitorOrError = await nativeMonitor(slicer.outputRate)
    const listen = monitorOrError?.ok ? monitorOrError : null
    if (generation !== captureGen.current || !wantLiveRef.current) {
      native.stop()
      for (const worker of workers) worker.terminate()
      if (listen) void listen.context.close()
      return
    }
    feed = listen?.port ?? null
    slice = listen ? slicer : null
    captureRef.current = {
      stream: null,
      context: listen?.context ?? null,
      source: null,
      node: listen?.node ?? null,
      monitor: listen?.monitor ?? null,
      slice,
      sliceTap: null,
      native,
      sampleRate,
      workers,
      tap: null,
      iq,
    }
    // A setting changed while this was starting has not reached the shell.
    if (inShell) {
      const now = decodeSettings(swap)
      native.tell({ kind: "tune", tune: now.tune })
      native.tell({ kind: "sensitivity", value: now.sensitivity })
      native.tell({ kind: "band", low: now.band.low, high: now.band.high })
      native.tell({ kind: "blanker", level: now.noiseBlanker })
      native.tell({ kind: "iqBalance", on: now.iqBalance })
    }
    setCaptureRate(sampleRate)
    setMonitorTick((tick) => tick + 1)
    lostDeviceRef.current = null
    setInputLost(null)
    setLive(true)
    setMode("live")
    setError("")
    const blocked = monitorOrError && !monitorOrError.ok ? monitorOrError.error : ""
    setListenBlocked(blocked)
    if (blocked) setListening(false)
    setStatus(`Live · ${inputName(deviceId)} at ${sampleRate} Hz${iq ? " · I/Q" : ""}${blocked ? ` · ${blocked}` : ""}`)
    await refreshBrowserInputs()
  }

  /**
   * Listen for a card the shell reads: the slice's audio played into an
   * AudioContext, where the monitor levels it and sets the volume. When the
   * webview cannot play it, the reason instead: the input still decodes, and
   * Listen is not offered.
   */
  async function nativeMonitor(sampleRate: number) {
    let context: AudioContext | null = null
    try {
      context = new AudioContext()
      await context.audioWorklet.addModule(new URL("./feed-worklet.js", import.meta.url))
      const node = new AudioWorkletNode(context, "fathom-feed", {
        numberOfInputs: 0,
        outputChannelCount: [1],
        processorOptions: { inputRate: sampleRate },
      })
      const monitor = new AudioMonitor(context, node)
      return { ok: true as const, context, node, monitor, port: node.port }
    } catch (err) {
      if (context) void context.close()
      const why = err instanceof Error && err.message ? ` (${err.message})` : ""
      return { ok: false as const, error: `Listen is not available for this input${why}; decoding goes on.` }
    }
  }

  async function startMic(requested: string) {
    const generation = ++captureGen.current
    wantLiveRef.current = true
    releaseCapture()
    const deviceId = await resolveInput(requested)
    if (generation !== captureGen.current || !wantLiveRef.current) return
    if (deviceId !== requested) setBrowserDevice(deviceId)
    if (isNativeInput(deviceId)) return startNative(deviceId, generation)
    const stream = await navigator.mediaDevices.getUserMedia({
      audio: micConstraints(deviceId, rawRate > 0 ? rawRate : undefined, inputFormatRef.current.iq),
    })
    if (generation !== captureGen.current || !wantLiveRef.current) {
      stream.getTracks().forEach((track) => track.stop())
      return
    }
    const context = new AudioContext()
    const source = context.createMediaStreamSource(stream)
    try {
      await context.audioWorklet.addModule(new URL("./mic-worklet.js", import.meta.url))
      await context.audioWorklet.addModule(new URL("./feed-worklet.js", import.meta.url))
    } catch (err) {
      stream.getTracks().forEach((track) => track.stop())
      void context.close()
      throw err
    }
    if (generation !== captureGen.current || !wantLiveRef.current) {
      stream.getTracks().forEach((track) => track.stop())
      void context.close()
      return
    }
    const { iq, swap } = inputFormatRef.current
    const node = new AudioWorkletNode(context, "fathom-mic", {
      channelCount: iq ? 2 : 1,
      channelCountMode: "explicit",
      channelInterpretation: "discrete",
      processorOptions: { stereo: iq },
    })
    node.port.onmessage = (event: MessageEvent<{ kind?: string }>) => {
      if (event.data?.kind === "mono") setError("That input gave one channel. I/Q needs a stereo SDR input (left I, right Q).")
    }
    // A copy of the input for the recorder, when one runs, and for Copy again.
    const tapPipe = new MessageChannel()
    node.port.postMessage({ kind: "target", port: tapPipe.port1 }, [tapPipe.port1])
    const tap = tapPipe.port2
    tap.onmessage = (event: MessageEvent<Float32Array>) => {
      recentRef.current?.push(event.data, tuneRef.current)
      const recorder = recorderRef.current
      if (!recorder) return
      if (!recorder.push(event.data)) {
        finishRecording()
        setStatus("Recording stopped at the size limit and saved.")
      }
    }
    const workers = spawnLiveWorkers(context.sampleRate, iq, swap, (port) =>
      node.port.postMessage({ kind: "target", port }, [port]),
    )
    for (const track of stream.getTracks()) {
      track.onended = () => {
        if (generation !== captureGen.current || !wantLiveRef.current) return
        if (captureRef.current?.stream !== stream) return
        noteInputLost(deviceId)
      }
    }
    source.connect(node)
    node.connect(context.destination)
    // Listen plays the slice: frames come here, are demodulated while Listen is on, and play through a feed.
    const slice = new ListenSlice(context.sampleRate, iq ? 2 : 1)
    const feed = new AudioWorkletNode(context, "fathom-feed", {
      numberOfInputs: 0,
      outputChannelCount: [1],
      processorOptions: { inputRate: slice.outputRate },
    })
    const pipe = new MessageChannel()
    node.port.postMessage({ kind: "target", port: pipe.port1 }, [pipe.port1])
    pipe.port2.onmessage = (event: MessageEvent<Float32Array>) => {
      if (!sliceOnRef.current) return
      const audio = slice.push(event.data)
      if (audio.length) feed.port.postMessage(audio, [audio.buffer])
    }
    const sliceTap = pipe.port2
    const monitor = new AudioMonitor(context, feed)
    captureRef.current = {
      stream,
      context,
      source,
      node,
      monitor,
      slice,
      sliceTap,
      native: null,
      sampleRate: context.sampleRate,
      workers,
      tap,
      iq,
    }
    setCaptureRate(context.sampleRate)
    setMonitorTick((tick) => tick + 1)
    lostDeviceRef.current = null
    setInputLost(null)
    setLive(true)
    setMode("live")
    setError("")
    const label = inputName(deviceId)
    setStatus(`Live · ${label} at ${context.sampleRate} Hz${iq ? " · I/Q" : ""}`)
    const inputs = await refreshBrowserInputs()
    // WebKitGTK records one channel twice, which mirrors every station about the dial.
    if (iq && inputs.some((device) => isNativeInput(device.deviceId)))
      setError("This window's browser input is mono, so I/Q shows every station twice. Pick a “(direct)” input.")
  }
  useSyncRef(startMicRef, startMic)
  useSyncRef(stopMicRef, stopMic)

  // Start the input at launch when the operator asked for that.
  const autoStarted = useRef(false)
  useEffect(() => {
    if (autoStarted.current || !prefs.autoStart || mode !== "live" || listener) return
    autoStarted.current = true
    void startMicRef.current(browserDevice).catch((err: unknown) => {
      setError(err instanceof Error ? err.message : "The input could not start.")
    })
  }, [prefs.autoStart, mode, listener, browserDevice])

  function startRecording() {
    const capture = captureRef.current
    if (!capture) return
    recorderRef.current = new Recorder(capture.sampleRate, capture.iq ? 2 : 1)
    setRecordSeconds(0)
  }

  /** Save what was recorded, if anything. Safe to call when nothing is recording. */
  function finishRecording() {
    const recorder = recorderRef.current
    recorderRef.current = null
    setRecordSeconds(null)
    if (!recorder || recorder.seconds <= 0) return
    const name = recordingName(recorder.startedAt, tuneRef.current.dialKhz, recorder.channels === 2)
    const blob = recorder.toBlob({ call: spotterCall, qth: pskSettings.grid, qrgKhz: tuneRef.current.dialKhz })
    lastRecordingRef.current = new File([blob], name, { type: "audio/wav" })
    setHasLastRecording(true)
    const clock = formatClock(recorder.seconds)
    const saved = (where: string) => setStatus(`Saved ${where} (${clock}). Play last opens it in Recording mode to copy it again.`)
    // The desktop app writes the file itself, so it can go on the shared list.
    if (shell) {
      const about = { startMs: recorder.startedAt.getTime(), seconds: recorder.seconds, khz: tuneRef.current.dialKhz, iq: recorder.channels === 2 }
      setStatus(`Saving ${name}`)
      keepRecording(name, blob, about).then((where) => {
        saved(where)
        tellStation("recording", "stopped", `Recorded ${clock} to ${name}`)
      }, (err: unknown) => {
        setError(`${String(err)}. The window saves the recording in place of the app.`)
        downloadRecording(blob, name)
      })
      return
    }
    downloadRecording(blob, name)
    saved(name)
  }

  function downloadRecording(blob: Blob, name: string) {
    const url = URL.createObjectURL(blob)
    const link = document.createElement("a")
    link.href = url
    link.download = name
    link.click()
    window.setTimeout(() => URL.revokeObjectURL(url), 60_000)
  }

  /** Decode a recording of any Fathom app here. */
  function openListed(entry: RecordingEntry) {
    openRecording(entry).then((file) => {
      setListOpen(false)
      if (live) {
        stopMic()
        setLive(false)
      }
      return takeFile(file)
    }).catch((err: unknown) => setError(String(err)))
  }

  /** Open the recording saved last in Offline, without a trip through Downloads. */
  function playLast() {
    const file = lastRecordingRef.current
    if (!file) return
    if (live) {
      stopMic()
      setLive(false)
    }
    void takeFile(file)
  }

  const recording = recordSeconds !== null
  useEffect(() => {
    if (!recording) return
    const timer = window.setInterval(() => setRecordSeconds(recorderRef.current?.seconds ?? null), 500)
    return () => window.clearInterval(timer)
  }, [recording])

  async function changeInputFormat(next: { iq: boolean; swap: boolean }) {
    setInputFormat(next)
    inputFormatRef.current = next
    try {
      localStorage.setItem(INPUT_FORMAT_KEY, JSON.stringify(next))
    } catch {
      // Storage refused: the choice still holds for this session.
    }
    if (!live && !wantLiveRef.current) return
    setError("")
    try {
      await startMic(browserDevice)
    } catch (err) {
      setError(err instanceof Error ? err.message : "That input could not be opened.")
    }
  }

  async function changeNativeRate(rate: number) {
    setNativeRate(rate)
    nativeRateRef.current = rate
    try {
      localStorage.setItem(NATIVE_RATE_KEY, String(rate))
    } catch {
      // Storage refused: the choice still holds for this session.
    }
    if (!live && !wantLiveRef.current) return
    setError("")
    try {
      await startMic(browserDevice)
    } catch (err) {
      setError(err instanceof Error ? err.message : "That rate did not open.")
    }
  }

  async function toggleMic() {
    if (live || inputLost) {
      stopMic()
      setLive(false)
      setStatus("Microphone stopped.")
      return
    }
    setError("")
    try {
      await startMic(browserDevice)
    } catch (err) {
      stopMic()
      setLive(false)
      setError(err instanceof Error ? err.message : "The microphone is not available.")
    }
  }

  async function pickBrowserInput(deviceId: string) {
    const previous = browserDevice
    setBrowserDevice(deviceId)
    if (deviceId) localStorage.setItem(AUDIO_INPUT_KEY, deviceId)
    else localStorage.removeItem(AUDIO_INPUT_KEY)
    if (!live && !wantLiveRef.current) return
    setError("")
    try {
      await startMic(deviceId)
    } catch (err) {
      setBrowserDevice(previous)
      if (previous) localStorage.setItem(AUDIO_INPUT_KEY, previous)
      else localStorage.removeItem(AUDIO_INPUT_KEY)
      setError(err instanceof Error ? err.message : "That input did not open.")
      try {
        await startMic(previous)
      } catch {
        if (wantLiveRef.current) noteInputLost(previous)
      }
    }
  }

  async function pickServerInput(device: string) {
    const previous = serverDevice
    setServerDevice(device)
    setError("")
    try {
      const headers: Record<string, string> = { "content-type": "application/json" }
      const token = apiToken()
      if (token) headers["x-api-token"] = token
      const response = await fetch("/api/audio/device", {
        method: "POST",
        headers,
        body: JSON.stringify({ device }),
      })
      const text = await response.text()
      if (!response.ok) throw new Error(text || "Could not switch the input.")
      const body = JSON.parse(text) as { device?: string }
      const name = body.device ?? device
      setServerDevice(name)
      setMode("live")
      setStatus(name ? `Listening on ${name}` : "Listening on the default input")
      void loadServerInputs()
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not switch the input.")
      try {
        const session = (await fetch("/api/session").then((response) => response.json())) as { audioDevice?: string }
        setServerDevice(session.audioDevice ?? previous)
      } catch {
        setServerDevice(previous)
      }
    }
  }

  const iq = recordingIsIq(analysis)
  const tune = tuneFor(iq)
  const shownDial = dialKhz + ritHz / 1000
  // Decode only CW segments: stations and spots above the band's CW end are
  // dropped everywhere: waterfall labels, copy, spot list, alerts, the telnet
  // port and PSK Reporter.
  const cwFilterKey = prefs.cwOnly ? `${prefs.planRegion}:${shownDial.toFixed(3)}:${JSON.stringify(tune)}` : "off"
  function channelRfHz(offsetHz: number): number {
    try {
      return rfHz(shownDial * 1000, offsetHz, tune)
    } catch {
      return Number.NaN
    }
  }
  /** The audio offset an RF frequency is heard at. The mapping is a straight line, so two points give it. */
  function offsetOfRf(rf: number): number | null {
    const base = channelRfHz(0)
    const slope = channelRfHz(1) - base
    if (!Number.isFinite(base) || !Number.isFinite(slope) || slope === 0) return null
    return (rf - base) / slope
  }
  function spotRfHz(spot: Spot): number {
    return typeof spot.rfHz === "number" && Number.isFinite(spot.rfHz) ? spot.rfHz : spot.frequencyKhz * 1000
  }
  function keepRfHz(hz: number): boolean {
    return !prefs.cwOnly || !Number.isFinite(hz) || inCwSegment(hz / 1000, prefs.planRegion)
  }
  function keepSpots<T extends Spot>(spots: T[]): T[] {
    return prefs.cwOnly ? spots.filter((spot) => keepRfHz(spotRfHz(spot))) : spots
  }
  const keepSpotsRef = useRef(keepSpots)
  useSyncRef(keepSpotsRef, keepSpots)

  // keepRfHz and channelRfHz follow the dial and the CW-only setting, which cwFilterKey names.
  const [copySeen, setCopySeen] = useState<{ analysis: Analysis | null; copyPaused: boolean; cwFilterKey: string } | null>(null)
  if (copySeen?.analysis !== analysis || copySeen.copyPaused !== copyPaused || copySeen.cwFilterKey !== cwFilterKey) {
    setCopySeen({ analysis, copyPaused, cwFilterKey })
    const channels = (analysis?.channels ?? []).filter((channel) => keepRfHz(channelRfHz(channel.frequencyHz)))
    const deleted = stillDeleted(deletedCopy, channels, channelRfHz)
    if (deleted !== deletedCopy) setDeletedCopy(deleted)
    setCopyRows((previous) => followChannels(previous, channels, copyPaused, channelRfHz, deleted))
  }

  // Spots hidden in one mode's list do not carry over to the other's. The list itself is reset with the mode above.
  useEffect(() => {
    hiddenSpots.current.clear()
  }, [mode])

  useEffect(() => {
    // A recording's rows show where in the file the call was copied, not when it was decoded.
    const spots = mode === "offline" ? withFileTimes(analysis?.spots ?? [], analysis?.channels ?? []) : (analysis?.spots ?? [])
    const incoming = keepSpots(spots)
    setSpotRows((previous) =>
      applySpotFeed(previous.filter((spot) => keepRfHz(spotRfHz(spot))), incoming, Date.now(), spotTtlMin * 60_000, hiddenSpots.current),
    )
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [analysis, spotTtlMin, cwFilterKey, mode])
  const shownSpanHz = (() => {
    if (!analysis) return null
    const spec = analysis.spectrogram
    const window = visibleBins(spec.freqMinHz, spec.binHz, spec.bins, shownView)
    return (window.bin1 - window.bin0) * spec.binHz
  })()
  const maxZoom = analysis ? zoomLimit(analysis.spectrogram.freqMinHz, analysis.spectrogram.binHz, analysis.spectrogram.bins, shownView) : MAX_ZOOM
  const ticks = analysis ? frequencyTicks({ ...analysis, dialKhz: shownDial }, (hz) => rfHz(shownDial * 1000, hz, tune), shownView, 10) : []
  const marks: StationMark[] = (() => {
    try {
      return stationMarks(analysis?.channels ?? [], spotRows, (offset) => rfHz(shownDial * 1000, offset, tune)).filter((mark) =>
        keepRfHz(mark.rfHz),
      )
    } catch {
      return []
    }
  })()
  // Where the radio is listening: the carrier heard at the sidetone pitch.
  const tunedRf = (() => {
    if (!catConnected && !listener) return null
    try {
      return rfHz(shownDial * 1000, iq ? 0 : pitchHz, tune)
    } catch {
      return null
    }
  })()
  const focus = stationAt(marks, selectedRf) ?? stationAt(marks, tunedRf, 40)
  // A drifting station keeps being followed: the selection moves with it, so
  // it never slides out of the 60 Hz the selection reaches.
  const followedRf = selectedRf !== null ? stationAt(marks, selectedRf)?.rfHz ?? null : null
  // Settles in one step: the selection moves onto the station, which is then 0 Hz away.
  if (followedRf !== null && selectedRf !== null && Math.abs(followedRf - selectedRf) > 5) setSelectedRf(followedRf)
  const focusRow = focus ? copyRows.find((row) => row.id === focus.id) : undefined
  // Listen where the followed station is in the audio, or at the pitch where a
  // click-to-tune puts it.
  const monitorHz = focus && !iq ? Math.round(focus.offsetHz) : pitchHz
  // The slice, as an audio offset like the stations on the waterfall.
  const sliceCenterRf = sliceAttached && followedRf !== null ? followedRf : sliceRf
  const sliceOffset = live && sliceCenterRf !== null ? offsetOfRf(sliceCenterRf) : null
  // Receiver audio has nothing below 0 Hz or above half the rate: a slice
  // moved there by a retune would hear the band's mirror image, so it goes quiet.
  const sliceRate = captureRate
  const sliceHeard =
    sliceOffset !== null &&
    (inputFormat.iq || (sliceOffset > monitorPrefs.sliceWidthHz / 2 && sliceOffset < sliceRate / 2 - monitorPrefs.sliceWidthHz / 2))
  const sliceOn = listening && sliceHeard
  useSyncRef(sliceOnRef, sliceOn)

  useEffect(() => {
    // A context made after the Start click's await can begin suspended.
    if (listening && live) void captureRef.current?.context?.resume().catch(() => {})
    const capture = captureRef.current
    if (capture?.slice) {
      // The slice is already filtered and at the pitch, so the monitor only levels it and sets the volume.
      if (sliceOffset !== null) capture.slice.set(sliceOffset, monitorPrefs.sliceWidthHz, pitchHz, inputFormat.swap)
      capture.monitor?.set(pitchHz, 0, sliceOn, monitorPrefs.volume, monitorPrefs.agc)
      return
    }
    // I/Q without a slice is not audio: playing it through a band-pass would not sound like the station.
    capture?.monitor?.set(
      monitorHz,
      monitorPrefs.widthHz,
      listening && live && !inputFormat.iq,
      monitorPrefs.volume,
      monitorPrefs.agc,
    )
  }, [monitorHz, monitorPrefs, listening, live, monitorTick, inputFormat.iq, inputFormat.swap, sliceOffset, sliceOn, pitchHz])

  // A new recording (or none) stops the old one.
  const [playerSeen, setPlayerSeen] = useState<RecordingPlayer | null | undefined>(undefined)
  if (playerSeen !== player) {
    setPlayerSeen(player)
    setPlaying(false)
    setPlaySec(0)
  }
  useEffect(() => {
    if (!player) return
    const stopListening = player.onEnd(() => {
      if (loopRef.current) {
        void player.play(0).catch(() => setPlaying(false))
        return
      }
      setPlaying(false)
      setPlaySec(player.seconds)
    })
    return () => {
      stopListening()
      player.dispose()
    }
  }, [player])

  // The playhead moves about 15 times a second while playing.
  useEffect(() => {
    if (!player || !playing) return
    let frame = 0
    let last = 0
    const step = (now: number) => {
      if (now - last > 66) {
        last = now
        setPlaySec(player.position())
      }
      frame = window.requestAnimationFrame(step)
    }
    frame = window.requestAnimationFrame(step)
    return () => window.cancelAnimationFrame(frame)
  }, [player, playing])

  // Playback hears what Listen would: the followed station through the filter.
  const focusOffset = focus ? focus.offsetHz : null
  useEffect(() => {
    player?.setListen(focusOffset, monitorPrefs.widthHz, listening, monitorPrefs.volume, monitorPrefs.agc)
  }, [player, focusOffset, monitorPrefs, listening])

  // The Listen box on the waterfall, brighter while listening. Drag its edges,
  // or turn the wheel over it, to set the width. With a recording playing it is
  // the playback filter on the followed station, and dragging it retunes; live
  // it is the Listen slice, and dragging it moves only what you hear.
  const listenCenter =
    mode === "offline" && player ? focusOffset : null
  const [boxDrag, setBoxDrag] = useState<{ startX: number; grabHz: number; centerHz: number; moved: boolean } | null>(null)
  const sliceBox = listenCenter === null && sliceOffset !== null
  const boxWidthHz = sliceBox ? monitorPrefs.sliceWidthHz : monitorPrefs.widthHz
  const boxCenter = boxDrag?.moved && !sliceBox ? boxDrag.centerHz : listenCenter ?? sliceOffset
  const passband = (() => {
    if (!analysis || boxCenter === null || !(boxWidthHz > 0)) return null
    const spec = analysis.spectrogram
    const at = (hz: number) => fractionInView(hz, spec.freqMinHz, spec.binHz, spec.bins, shownView)
    const lowHz = boxCenter - boxWidthHz / 2
    const highHz = boxCenter + boxWidthHz / 2
    const a = at(lowHz) ?? (at(highHz) !== null ? 0 : null)
    const b = at(highHz) ?? (at(lowHz) !== null ? 1 : null)
    if (a === null || b === null) return null
    const left = Math.min(a, b)
    const right = Math.max(a, b)
    if (right < 0 || left > 1) return null
    return { centerHz: boxCenter, left, right, slice: sliceBox }
  })()
  /** Move the slice to an audio offset, letting go of the followed station. */
  function moveSlice(offsetHz: number) {
    const rf = channelRfHz(offsetHz)
    if (!Number.isFinite(rf)) return
    setSliceRf(Math.round(rf))
    setSliceAttached(false)
  }
  // The SNR chart measures what the box shows, in audio Hz: the Listen slice
  // live. On I/Q with no slice yet, it measures around the followed station,
  // as wide as the slice setting.
  const snrCenter = listenCenter ?? sliceOffset ?? (live && inputFormat.iq && focus ? focus.offsetHz : null)
  const snrWidth = listenCenter !== null ? monitorPrefs.widthHz : monitorPrefs.sliceWidthHz
  const snrBand = waterfall.snrChart && snrCenter !== null && snrWidth > 0 ? { low: snrCenter - snrWidth / 2, high: snrCenter + snrWidth / 2 } : null
  const snrMarker = (() => {
    if (!snrBand || listenCenter !== null || sliceOffset !== null || !analysis) return null
    const spec = analysis.spectrogram
    const a = fractionInView(snrBand.low, spec.freqMinHz, spec.binHz, spec.bins, shownView)
    const b = fractionInView(snrBand.high, spec.freqMinHz, spec.binHz, spec.bins, shownView)
    if (a === null || b === null) return null
    return { left: Math.min(a, b), right: Math.max(a, b) }
  })()
  useSyncRef(snrBandRef, snrBand)
  const snrKey = snrBand ? `${snrBand.low}|${snrBand.high}` : ""
  useEffect(() => {
    const band = snrBandRef.current
    const msg: LiveIn = { kind: "snrBand", low: band?.low ?? 0, high: band?.high ?? 0 }
    tellLive(msg)
  }, [snrKey, live])
  useEffect(() => {
    if (!waterfall.snrChart) return
    const timer = window.setInterval(() => setSnrVersion(snrHistory.version), 1000)
    return () => window.clearInterval(timer)
  }, [waterfall.snrChart, snrHistory])
  function hzAtClientX(clientX: number): number | null {
    const canvas = waterfallRef.current
    if (!canvas || !analysis) return null
    const spec = analysis.spectrogram
    const rect = canvas.getBoundingClientRect()
    return offsetHzInView((clientX - rect.left) / (rect.width || 1), spec.freqMinHz, spec.binHz, spec.bins, shownView)
  }
  const wheelRef = useRef<(event: WheelEvent) => void>(() => {})
  // The wheel over the passband sets its width. Anywhere else it zooms
  // around the pointer; Shift+wheel (or a sideways scroll) pans.
  const handleWheel = (event: WheelEvent) => {
    const canvas = waterfallRef.current
    const delta = event.deltaY || event.deltaX
    if (!canvas || !analysis || delta === 0) return
    const rect = canvas.getBoundingClientRect()
    const x = (event.clientX - rect.left) / (rect.width || 1)
    if (passband && !event.shiftKey) {
      // A narrow filter is a sliver at low zoom, so the wheel works near it too.
      const margin = Math.max(12 / (rect.width || 1), (passband.right - passband.left) / 4)
      if (x >= passband.left - margin && x <= passband.right + margin) {
        event.preventDefault()
        const direction = event.deltaY < 0 ? 1 : -1
        if (passband.slice) setMonitorPrefs((p) => ({ ...p, sliceWidthHz: stepSliceWidth(p.sliceWidthHz, direction) }))
        else setMonitorPrefs((p) => ({ ...p, widthHz: stepWidth(p.widthHz, direction) }))
        return
      }
    }
    event.preventDefault()
    const spec = analysis.spectrogram
    if (event.shiftKey || (event.deltaX !== 0 && Math.abs(event.deltaX) > Math.abs(event.deltaY))) {
      if (waterfall.zoom <= 1) return
      setWaterfall((view) => ({ ...view, ...panBy({ ...view, band: shownView.band }, Math.sign(delta) * 0.1, spec.freqMinHz, spec.binHz, spec.bins) }))
      return
    }
    // Trackpads send many small steps; a mouse notch is about 100.
    const factor = Math.pow(1.25, Math.max(-3, Math.min(3, -event.deltaY / 100)))
    setWaterfall((view) => ({ ...view, ...zoomAt({ ...view, band: shownView.band }, x, factor, spec.freqMinHz, spec.binHz, spec.bins) }))
  }
  useSyncRef(wheelRef, handleWheel)
  // Kept by the element, because a panel of the workspace can move.
  const onWheel = useCallback((element: HTMLElement | null) => {
    if (!element) return
    const turned = (event: WheelEvent) => wheelRef.current(event)
    element.addEventListener("wheel", turned, { passive: false })
    return () => element.removeEventListener("wheel", turned)
  }, [])
  const spectrumBox = useCallback((element: HTMLCanvasElement | null) => {
    spectrumRef.current = element
    const off = onWheel(element)
    return () => {
      spectrumRef.current = null
      off?.()
    }
  }, [onWheel])
  // A canvas in a new place is empty, and a recording that stands still would not paint it.
  const waterfallBox = useCallback((element: HTMLCanvasElement | null) => {
    waterfallRef.current = element
    if (!element) return
    const sizes = new ResizeObserver(() => setPaintTick((tick) => tick + 1))
    sizes.observe(element)
    return () => {
      sizes.disconnect()
      waterfallRef.current = null
    }
  }, [])

  useEffect(() => {
    try {
      localStorage.setItem(PSK_KEY, JSON.stringify(pskSettings))
    } catch {
      // Private mode: it just won't be remembered.
    }
  }, [pskSettings])

  // The desktop app reports only while this is on, as the spot port's call.
  const spotterCall = spotFeed?.call ?? ""
  useEffect(() => {
    if (!shell || listener) return
    let stale = false
    void configurePsk(pskSettings, false).then((reply) => {
      if (stale) return
      setPskStatus(reply.status)
      if (reply.error && pskSettings.enabled) {
        setPskError(reply.error)
        setPskSettings((old) => ({ ...old, enabled: false }))
      }
    })
    return () => {
      stale = true
    }
  }, [shell, listener, pskSettings, spotterCall, offline])

  // A listener keeps its own setting (its config file or --psk-reporter).
  const pskVisible = settingsOpen && settingsTab === "station"
  useEffect(() => {
    if (!pskVisible || (!shell && !listener)) return
    let stop = false
    const tick = () =>
      void readPsk(listener).then((status) => {
        if (stop || !status) return
        setPskStatus(status)
        if (listener) setPskSettings((old) => (old.enabled === status.enabled ? old : { ...old, enabled: status.enabled, grid: status.grid || old.grid }))
      })
    tick()
    const id = window.setInterval(tick, 10_000)
    return () => {
      stop = true
      window.clearInterval(id)
    }
  }, [pskVisible, shell, listener])

  async function setPskOn(on: boolean) {
    setPskError("")
    if (on) {
      const blocker = listener ? (normalizeGrid(pskSettings.grid) ? null : pskBlocker("x", pskSettings.grid)) : pskBlocker(spotterCall, pskSettings.grid)
      if (blocker) {
        setPskError(blocker)
        return
      }
    }
    const next = { ...pskSettings, enabled: on, grid: normalizeGrid(pskSettings.grid) ?? pskSettings.grid }
    if (listener) {
      const reply = await configurePsk(next, true)
      if (reply.status) setPskStatus(reply.status)
      if (reply.error) {
        setPskError(reply.error)
        return
      }
    }
    setPskSettings(next)
  }

  function togglePlay() {
    if (!player) return
    if (player.playing) {
      player.pause()
      setPlaying(false)
      setPlaySec(player.position())
      return
    }
    setPlaying(true)
    void player.play().catch(() => {
      setPlaying(false)
      setError("Could not play the recording on this computer's audio output.")
    })
  }

  function seekTo(seconds: number) {
    if (!player) return
    player.seek(seconds)
    setPlaySec(player.position())
  }

  useEffect(() => {
    try {
      localStorage.setItem(PREFS_KEY, writePrefs(prefs))
    } catch {
      // Private windows can refuse storage. The choices still hold for now.
    }
    const root = document.documentElement
    root.dataset.theme = prefs.theme
    root.style.fontSize = `${16 * prefs.textScale}px`
  }, [prefs])

  // System theme: ask the desktop app for the Qt / GTK palette, again whenever
  // the window comes back to the front (the operator may have changed it).
  useEffect(() => {
    const root = document.documentElement
    if (prefs.theme !== "system") {
      applyPalette(root, null, null)
      return
    }
    let stopped = false
    const load = () =>
      void readSystemTheme().then((theme) => {
        if (stopped) return
        setSystemTheme(theme)
        applyPalette(root, theme?.palette ?? null, theme?.dark ?? null)
      })
    load()
    window.addEventListener("focus", load)
    return () => {
      stopped = true
      window.removeEventListener("focus", load)
    }
  }, [prefs.theme])

  // Remember where each band was last used, once the dial has settled.
  useEffect(() => {
    if (!(dialKhz > 0)) return
    const timer = window.setTimeout(() => {
      setPrefs((old) => {
        const memory = rememberBand(old.bandMemory, Number(dialKhz.toFixed(3)))
        return memory === old.bandMemory ? old : { ...old, bandMemory: memory }
      })
    }, 3000)
    return () => window.clearTimeout(timer)
  }, [dialKhz])

  useEffect(() => {
    try {
      localStorage.setItem(LOG_KEY, JSON.stringify(contestLog))
    } catch {
      // Storage full or refused: the log still holds for this visit.
    }
  }, [contestLog])
  useEffect(() => {
    try {
      if (ctyText) localStorage.setItem(CTY_KEY, ctyText)
      else localStorage.removeItem(CTY_KEY)
    } catch {
      // Storage full or refused: reload cty.dat next time.
    }
  }, [ctyText])
  useEffect(() => {
    try {
      if (masterText) {
        localStorage.setItem(MASTER_KEY, masterText)
        localStorage.setItem(MASTER_NAME_KEY, masterName)
      } else {
        localStorage.removeItem(MASTER_KEY)
        localStorage.removeItem(MASTER_NAME_KEY)
      }
    } catch {
      // Storage full or refused: load Master.scp again next time.
    }
  }, [masterText, masterName])

  // Logger contact broadcasts, desktop app only, and only when turned on.
  useEffect(() => {
    if (!shell) return
    let stopped = false
    if (!prefs.contactLogListen) {
      void listenContactLog(null).then((status) => {
        if (!stopped) setContactLogStatus(status)
      })
      return () => {
        stopped = true
      }
    }
    const take = (status: LogStatus | null) => {
      if (stopped || !status) return
      setContactLogStatus(status)
      if (status.events.length) {
        contactLogSeq.current = status.events[status.events.length - 1].seq
        setContestLog((log) => applyLogEvents(log, status.events))
      }
    }
    void listenContactLog(prefs.contactLogAddress).then(take)
    const timer = window.setInterval(() => void pollContactLog(contactLogSeq.current).then(take), 2000)
    return () => {
      stopped = true
      window.clearInterval(timer)
    }
  }, [shell, prefs.contactLogListen, prefs.contactLogAddress])

  async function takeCty(file: File) {
    const text = await file.text()
    const parsed = parseCty(text)
    if (parsed.entities < 10) {
      setError(`${file.name} does not look like a cty.dat file.`)
      return
    }
    setCtyText(text)
    setStatus(`Loaded ${file.name}: ${parsed.entities} countries.`)
  }

  async function takeLog(file: File) {
    const contacts = readLog(await file.text())
    if (!contacts.length) {
      setError(`No contacts with a call and a band were found in ${file.name}.`)
      return
    }
    setContestLog((log) => mergeLog(log, contacts))
    setStatus(`Read ${contacts.length} contacts from ${file.name}.`)
  }

  /** Mark the followed call worked on its band, or unmark it. */
  function toggleWorked() {
    if (!focus?.call) {
      setStatus("Follow a station with a call first (click it, or press ↑ / ↓).")
      return
    }
    const band = bandOf(focus.rfHz / 1000)
    if (!band) return
    const call = focus.call.toUpperCase()
    const known = contestLog.some((qso) => qso.call === call && qso.band === band)
    setContestLog((log) => (known ? removeContact(log, call, band) : mergeLog(log, [{ call, band }])))
    setStatus(known ? `${call} is no longer marked worked on ${band} m.` : `${call} marked worked on ${band} m.`)
  }

  /** The skimmer click line for loggers on the spot port. Quiet when there is no port. */
  function tellLogger(call: string, khz: number) {
    if (call) void announceClick(call, khz, listener, apiToken())
    if (call && canPick) sayPicked(call, khz * 1000)
  }

  /** A word in the copy: a call goes to the logger, anything else to the clipboard, cut numbers spelled out. */
  async function takeWord(word: string, khz: number) {
    const clean = word.trim().replace(/^<|>$/g, "")
    if (!clean) return
    const isCall = looksLikeCall(clean)
    const text = isCall ? clean.toUpperCase() : uncut(clean)
    if (isCall) tellLogger(text, khz)
    try {
      await navigator.clipboard.writeText(text)
      setStatus(isCall ? `${text} sent to your logger and copied.` : `Copied ${text} for the exchange.`)
    } catch {
      setStatus(isCall ? `${text} sent to your logger.` : `Could not reach the clipboard. The word is ${text}.`)
    }
  }

  const watchRules = useMemo(() => parseWatchList(prefs.watchList), [prefs.watchList])
  useEffect(() => {
    const fresh = newAlerts(keepSpotsRef.current(analysis?.spots ?? []), watchRules, alertMemory.current, Date.now())
    if (!fresh.length) return
    setAlerts((old) => [
      ...old.slice(-4),
      ...fresh.map((spot, n) => ({ id: Date.now() + n, call: spot.callsign, khz: spot.frequencyKhz, rfHz: spot.rfHz })),
    ])
    for (const spot of fresh) tellStation("watch", "heard", `${spot.callsign} from the watch list is on ${spot.frequencyKhz.toFixed(1)} kHz`, spot.callsign, spot.rfHz)
    if (prefs.alertSound) beep()
    if (prefs.alertNotify && typeof Notification !== "undefined" && Notification.permission === "granted") {
      for (const spot of fresh) new Notification(`${spot.callsign} on ${spot.frequencyKhz.toFixed(1)} kHz`, { body: "FathomCW watch list" })
    }
  }, [analysis, watchRules, prefs.alertSound, prefs.alertNotify])
  useEffect(() => {
    if (!alerts.length) return
    const timer = window.setTimeout(() => setAlerts((old) => old.slice(1)), 30_000)
    return () => window.clearTimeout(timer)
  }, [alerts])

  useEffect(() => {
    try {
      localStorage.setItem(MONITOR_KEY, writeMonitor(monitorPrefs))
    } catch {
      // Private windows can refuse storage. The controls still work.
    }
  }, [monitorPrefs])

  useEffect(() => {
    if (!shell) return
    let stopped = false
    const poll = async () => {
      const status = await readSpotFeed()
      if (stopped || !status) return
      setSpotFeed(status)
      setSpotCall((typed) => (typed === "" ? status.call : typed))
      setPortAddress((typed) => (typed === "" ? status.address : typed))
    }
    void poll()
    const timer = window.setInterval(() => void poll(), settingsOpen ? 2000 : 10_000)
    return () => {
      stopped = true
      window.clearInterval(timer)
    }
  }, [shell, settingsOpen])

  // The logger says over the station whether this entry is unassisted.
  useEffect(() => {
    if (!shell) return
    let stopped = false
    const poll = async () => {
      const view = await readContest()
      if (!stopped && view) setContestView((old) => (sameContest(old, view) ? old : view))
    }
    void poll()
    const timer = window.setInterval(() => void poll(), 1000)
    return () => {
      stopped = true
      window.clearInterval(timer)
    }
  }, [shell])
  // The stations FathomLogger lists, to mark on the waterfall.
  const [loggerList, setLoggerList] = useState<BandMarker[]>([])
  const [listedAt, setListedAt] = useState(0)
  useEffect(() => {
    if (!shell || !prefs.markers) return
    let stopped = false
    const poll = async () => {
      const next = await readBandMarkers()
      if (stopped) return
      setLoggerList((old) => (sameMarkers(old, next) ? old : next))
      if (next.length) setListedAt(Date.now())
    }
    void poll()
    const timer = window.setInterval(() => void poll(), 1000)
    return () => {
      stopped = true
      window.clearInterval(timer)
      setLoggerList([])
    }
  }, [shell, prefs.markers])
  // What another app picked is followed here. The radio stays where it is.
  const pickedAt = useRef(0)
  const followPickRef = useRef<(call: string, app: string) => void>(() => {})
  useEffect(() => {
    if (!shell || !prefs.followPicks) return
    pickedAt.current = Date.now()
    const timer = window.setInterval(() => void readPicked().then((picked) => {
      if (!picked || picked.atMs <= pickedAt.current) return
      pickedAt.current = picked.atMs
      followPickRef.current(picked.call, appName(picked.app))
    }), 500)
    return () => window.clearInterval(timer)
  }, [shell, prefs.followPicks])
  useSyncRef(followPickRef, (call: string, app: string) => {
    if (hideCopy || mode !== "live") return
    const mark = marks.find((m) => m.call === call)
    if (mark) setSelectedRf(mark.rfHz)
    setStatus(mark ? `${call} was picked in ${app}. The radio has not moved.` : `${call} was picked in ${app}. It is not copied here now.`)
  })
  const bandMarkers = hideCopy || mode !== "live" ? [] : loggerList
  // What was listed before goes as well.
  const [hidSeen, setHidSeen] = useState(hideCopy)
  if (hidSeen !== hideCopy) {
    setHidSeen(hideCopy)
    if (hideCopy) {
      setSpotRows([])
      setCopyRows([])
      setAlerts([])
      setRecentOpen(false)
    }
  }

  // A logger on the spot port can color calls (SKIMMER/STATUS). Poll for them.
  useEffect(() => {
    if (!shell && !listener) return
    let stopped = false
    const poll = async () => {
      const state = await readLogger(listener && !shell, apiToken())
      if (!stopped && state) setLoggerMarks((old) => (sameMarks(old, state.marks) ? old : state.marks))
    }
    void poll()
    const timer = window.setInterval(() => void poll(), 3000)
    return () => {
      stopped = true
      window.clearInterval(timer)
    }
  }, [shell, listener])

  async function applySpotPort(password?: string) {
    try {
      const status = await saveSpotPort(portAddress, password)
      setSpotFeed(status)
      setPortAddress(status.address)
      setPortPassword("")
      setPortError("")
    } catch (err) {
      setPortError(err instanceof Error ? err.message : String(err))
    }
  }

  // The listener's port is set with its flags; show what it is using.
  useEffect(() => {
    if (!listener || !settingsOpen) return
    void readListenerTelnet(apiToken()).then((telnet) => telnet && setListenerTelnet(telnet))
  }, [listener, settingsOpen])

  async function applySpotCall(call = spotCall) {
    try {
      const status = await saveSpotCall(call)
      setSpotFeed(status)
      setSpotCall(status.call)
      setSpotCallError("")
    } catch (err) {
      setSpotCallError(err instanceof Error ? err.message : String(err))
    }
  }
  const focusCopy = focusRow?.text ?? ""
  // While a recording plays, copy not yet reached is dimmed.
  const focusChannel = focus && player ? analysis?.channels.find((channel) => channel.id === focus.id) : undefined
  const heardLength =
    focusChannel && (playing || playSec > 0)
      ? playedLength(focusChannel.chars, focusChannel.text.length, focusCopy, playSec)
      : focusCopy.length
  const confirmedCalls = spotRows.filter((spot) => spot.confirmed).map((spot) => spot.callsign)
  const focusUnsure = unsureCalls(focusCopy, confirmedCalls)
  const focusSplit = focus && focusCopy ? splitOf({ call: focus.call, rfHz: focus.rfHz, text: focusCopy }, marks.filter((mark) => mark.id !== focus.id)) : null
  // The newest unsure calls.
  const doubts = [...focusUnsure].filter(looksLikeCall).slice(-3).map((word) => ({ word, others: alternatives(word, focusCopy, confirmedCalls, master) })).filter((doubt) => doubt.others.length > 0)
  // Only a recording has the time of each character. Live, Copy again has it.
  const talk = mode === "offline" && focus && talkOpen
    ? conversation((analysis?.channels ?? []).map((c) => {
        const mark = marks.find((m) => m.id === c.id)
        return { id: String(c.id), call: mark?.call ?? "", rfHz: mark?.rfHz ?? NaN, chars: (c.chars ?? []).map(({ ch, timeSec }) => ({ ch, atMs: timeSec * 1000 })) }
      }), String(focus.id))
    : []
  const focusCalls = focus ? [focus.call, ...(analysis?.channels.find((channel) => channel.id === focus.id)?.callsigns ?? [])].filter(Boolean) : []
  const labels = (() => {
    if (!analysis) return []
    const spec = analysis.spectrogram
    const items: { mark: StationMark; left: number; star: boolean; detail: string }[] = []
    for (const mark of marks) {
      const left = fractionInView(mark.offsetHz, spec.freqMinHz, spec.binHz, spec.bins, shownView)
      if (left === null) continue
      const listed = loggerMarkOf(mark, bandMarkers)
      items.push({ mark, left, star: Boolean(mark.call && watched(mark.call, watchRules)) || Boolean(listed && standingMark(listed)), detail: [listed && referenceOf(listed), prefs.labelDetail && labelDetail(mark)].filter(Boolean).join(" ") })
    }
    // Labels that would overlap stack into rows; past those, the weaker station's label is left out.
    return placeStationLabels(items, labelsWidth, focus?.id ?? null)
  })()
  // Band-plan lines and bookmarks, placed by RF so they stay put while the
  // waterfall zooms or the radio moves.
  /** Center the zoomed waterfall on an RF frequency (Shift-click on a station). */
  const centerOnRf = (rf: number) => {
    let offset: number | null = null
    try {
      offset = offsetForRf(rf, (hz) => rfHz(shownDial * 1000, hz, tune))
    } catch {
      return
    }
    if (offset === null) return
    const hz = offset
    setWaterfall((view) => ({ ...view, centerHz: hz, zoom: Math.max(view.zoom, 2) }))
  }
  const placeRf = (khz: number): number | null => {
    if (!analysis) return null
    const spec = analysis.spectrogram
    try {
      const offset = offsetForRf(khz * 1000, (hz) => rfHz(shownDial * 1000, hz, tune))
      return offset === null ? null : fractionInView(offset, spec.freqMinHz, spec.binHz, spec.bins, shownView)
    } catch {
      return null
    }
  }
  const planLines: { mark: PlanMark; left: number }[] = []
  if (prefs.bandPlan) {
    for (const mark of prefs.usEdges ? [...bandPlanFor(prefs.planRegion), ...US_LICENSE_MARKS] : bandPlanFor(prefs.planRegion)) {
      const left = placeRf(mark.khz)
      if (left !== null) planLines.push({ mark, left })
    }
  }
  // The CW segment of the band on screen, shaded on the frequency scale.
  const cwShade = (() => {
    if (!prefs.bandPlan || !analysis) return null
    const segment = cwSegment(shownDial, prefs.planRegion)
    if (!segment) return null
    const spec = analysis.spectrogram
    const window = visibleBins(spec.freqMinHz, spec.binHz, spec.bins, shownView)
    const widthHz = (window.bin1 - window.bin0) * spec.binHz
    const at = (khz: number) => {
      try {
        const offset = offsetForRf(khz * 1000, (hz) => rfHz(shownDial * 1000, hz, tune))
        return offset === null || !(widthHz > 0) ? null : (offset - window.minHz) / widthHz
      } catch {
        return null
      }
    }
    const a = at(segment.lowKhz)
    const b = at(segment.highKhz)
    if (a === null || b === null) return null
    const left = Math.max(0, Math.min(a, b))
    const right = Math.min(1, Math.max(a, b))
    return right > left ? { left, right, ...segment } : null
  })()
  const bookmarkFlags = prefs.bookmarks.flatMap((bookmark) => {
    const left = placeRf(bookmark.khz)
    return left === null ? [] : [{ bookmark, left }]
  })

  const pinFlags = copyRows.flatMap((row) => {
    const left = row.pinned ? placeRf(row.rfHz / 1000) : null
    return left === null ? [] : [{ row, left }]
  })
  const liveRing = mode === "live" ? analysis?.spectrogram.ring ?? null : null
  const linkedAt = linkedRf === null ? null : placeRf(linkedRf / 1000)
  // The frequencies on the air at the edges of the picture.
  const edges = (() => {
    if (!analysis || mode !== "live") return null
    const spec = analysis.spectrogram
    const window = visibleBins(spec.freqMinHz, spec.binHz, spec.bins, shownView)
    try {
      return { left: rfHz(shownDial * 1000, window.minHz, tune), right: rfHz(shownDial * 1000, window.minHz + (window.bin1 - window.bin0) * spec.binHz, tune) }
    } catch {
      return null
    }
  })()
  const reportedHz = bandMarkers.filter((m) => listedAt - m.heard_ms < 10 * 60_000).map((m) => m.freq_hz)
  const rowsHeard = useRef(0)
  useEffect(() => {
    if (!analysis || mode !== "live" || !prefs.occupancy) return
    try {
      rowsHeard.current = hearBand(occupancy, analysis.spectrogram, (hz) => rfHz(shownDial * 1000, hz, tune), shownView.fit ? shownView.band : null, rowsHeard.current, Date.now())
    } catch {
      // The decoder is still loading, or no dial is known.
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [analysis])
  const clearFrom = useRef({ edges, near: tunedRf, reportedHz })
  useSyncRef(clearFrom, { edges, near: tunedRf, reportedHz })
  const [clearHz, setClearHz] = useState<number | null>(null)
  useEffect(() => {
    if (!prefs.occupancy) return
    const timer = window.setInterval(() => {
      const { edges, near, reportedHz } = clearFrom.current
      if (!edges) return setClearHz(null)
      const [low, high] = [Math.min(edges.left, edges.right), Math.max(edges.left, edges.right)]
      setClearHz(occupancy.clearNear(low, high, CLEAR_HZ, near ?? (low + high) / 2, reportedHz))
    }, 1000)
    return () => {
      window.clearInterval(timer)
      setClearHz(null)
    }
  }, [occupancy, prefs.occupancy])
  const linked = (rf: number | undefined) => linkedRf !== null && rf !== undefined && Math.abs(rf - linkedRf) <= 40
  /** Links whatever is hovered or focused to the same signal elsewhere on the page. */
  const linking = (rf: number | undefined) => ({
    onMouseEnter: () => setLinkedRf(rf !== undefined && Number.isFinite(rf) ? rf : null),
    onMouseLeave: () => setLinkedRf(null),
  })

  // A recording open in Offline: clicks follow stations in the file and never
  // move the live radio. Only an explicit "Tune the radio" does.
  const recordingOpen = mode === "offline" && analysis !== null
  useSyncRef(recordingOpenRef, recordingOpen)
  // Nothing to move (or a recording is open): band buttons and bookmarks set the dial label.
  const noRadioToMove = (!catConnected && (!listener || mode === "offline")) || recordingOpen

  /** Bookmark the followed station, else where the radio listens, else the dial. */
  function bookmarkHere() {
    const khz = focus ? focus.rfHz / 1000 : tunedRf !== null ? tunedRf / 1000 : shownDial
    const label = focus?.call || ""
    setPrefs((old) => ({ ...old, bookmarks: addBookmark(old.bookmarks, khz, label) }))
    setStatus(`Bookmarked ${label ? `${label} at ` : ""}${khz.toFixed(1)} kHz. Rename it in Settings → Bookmarks.`)
  }

  /** The digit readout moved the dial: retune the radio there, or set the label. */
  async function dialFromDigits(khz: number) {
    if (!(khz > 0)) return
    if (noRadioToMove) {
      setDialKhz(Number(khz.toFixed(3)))
      return
    }
    try {
      // Tune so the new dial lands where the old one was relative to the pitch.
      const rf = rfHz(khz * 1000, iq ? 0 : pitchHz, tune)
      setStatus(await tuneRadio(rf, rf / 1000, { pitchHz, sideband, dialReference, iq }, dialMap))
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not tune.")
    }
  }

  /** Whether the radio was asked to go there. */
  async function goBookmark(khz: number): Promise<boolean> {
    if (noRadioToMove) {
      setDialKhz(khz)
      setStatus(recordingOpen ? RECORDING_DIAL : `${DIAL_SET}${khz.toFixed(1)} kHz. Tune your radio there too.`)
      return false
    }
    try {
      followRf(khz * 1000)
      setStatus(await tuneRadio(khz * 1000, khz, { pitchHz, sideband, dialReference, iq }, dialMap))
      return true
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not tune.")
      return false
    }
  }

  // Follow one beacon from band to band, only after Follow is pressed and
  // never from an earlier session. Anything the operator does ends it.
  const [beacon, setBeacon] = useState("")
  const [beaconChoice, setBeaconChoice] = useState(BEACON_CALLS[0])
  const beaconPut = useRef<number | null>(null)
  function followBeacon(call: string) {
    beaconPut.current = null
    setBeacon(call)
    if (!call) setStatus("Stopped following the beacon.")
  }
  const beaconView = () => ({ put: beaconPut.current, at: tunedRf === null ? null : tunedRf / 1000, radio: !noRadioToMove, sending: sendOpen })
  const beaconTurn = async (call: string) => {
    const stop = whyStop(beaconView())
    if (stop) {
      setBeacon("")
      setStatus(stop)
      return
    }
    const khz = beaconKhz(call, Date.now())
    if (khz === beaconPut.current) return
    if (await goBookmark(khz)) beaconPut.current = khz
    else setBeacon("")
  }
  const beaconTurnRef = useRef(beaconTurn)
  useSyncRef(beaconTurnRef, beaconTurn)
  useEffect(() => {
    if (!beacon) return
    let timer = 0
    const turn = () => {
      void beaconTurnRef.current(beacon)
      timer = window.setTimeout(turn, nextTurnIn(Date.now()))
    }
    turn()
    return () => window.clearTimeout(timer)
  }, [beacon])
  // Opening Send or losing the radio ends it at once, not at the next turn.
  useEffect(() => {
    if (beacon && (sendOpen || noRadioToMove)) void beaconTurnRef.current(beacon)
  }, [beacon, sendOpen, noRadioToMove])
  // Whose turn it is, while the radio is on one of their frequencies.
  const [beaconClock, setBeaconClock] = useState(Date.now)
  const beaconHere = tunedRf === null ? undefined : beaconOn(tunedRf / 1000, beaconClock)
  const onBeacons = beaconHere !== undefined
  useEffect(() => {
    if (!onBeacons) return
    let timer = 0
    const tick = () => {
      setBeaconClock(Date.now())
      timer = window.setTimeout(tick, TURN_MS - (Date.now() % TURN_MS))
    }
    tick()
    return () => window.clearTimeout(timer)
  }, [onBeacons])

  const stepRef = useRef<(direction: 1 | -1) => void>(() => {})
  const stepStation = (direction: 1 | -1) => {
    const from = focus?.rfHz ?? selectedRf ?? tunedRf ?? (direction > 0 ? -Infinity : Infinity)
    const next = nextStation(marks, from, direction)
    if (next) void pickStation(next)
  }
  useSyncRef(stepRef, stepStation)

  const currentBand = bandOf(shownDial)
  // 2 m is only a button for a transverter (or a radio already there).
  const bandButtons = BANDS.filter((band) => band.name !== "2" || transverterKhz > 0 || currentBand === "2")

  /** Band buttons: the radio goes to where you last were on that band, else its CW end. */
  async function goBand(name: string) {
    // Keep where the dial is now (a VFO knob turn may not have settled into
    // the band memory yet) before leaving the band.
    const memory = dialKhz > 0 ? rememberBand(prefs.bandMemory, Number(dialKhz.toFixed(3))) : prefs.bandMemory
    if (memory !== prefs.bandMemory) setPrefs((old) => ({ ...old, bandMemory: rememberBand(old.bandMemory, Number(dialKhz.toFixed(3))) }))
    const khz = bandTarget(name, memory)
    if (khz === null) return
    // No radio to move (or a recording open in Offline): the buttons set the dial label.
    if (noRadioToMove) {
      setDialKhz(khz)
      setStatus(recordingOpen ? RECORDING_DIAL : `${DIAL_SET}${khz.toFixed(1)} kHz (${name} m). Tune your radio there too.`)
      return
    }
    try {
      // The band memory is a dial: it goes to the radio as is, whatever mode
      // the radio's own band memory puts it in.
      setStatus(await tuneDial(khz, { pitchHz, sideband, dialReference, iq }, dialMap))
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not change band.")
    }
  }

  async function copyFocusCall() {
    const call = focus?.call
    if (!call) {
      setStatus("Follow a station with a call first (click it, or press ↑ / ↓).")
      return
    }
    try {
      await navigator.clipboard.writeText(call)
      setStatus(`Copied ${call}. Paste it into your logger.`)
    } catch {
      setStatus(`Could not reach the clipboard. The call is ${call}.`)
    }
  }

  const handleKey = (event: KeyboardEvent) => {
    // Practice has its own keys, and none of them may move the radio. Neither
    // may the arrows and Enter that someone reads the manual with.
    if (event.defaultPrevented || event.isComposing || practiceOpen || recentOpen || helpOpen) return
    // A drawer owns its arrows. Enter and Space on a control activate only
    // that control, never a tune or playback command behind it.
    const target = event.target instanceof HTMLElement ? event.target : null
    if (settingsOpen || target?.closest('[role="dialog"], [role="menu"], [contenteditable="true"]')) return
    if ((event.key === "Enter" || event.key === " ") && target?.closest('button, summary, a[href], [role="button"], [role="tab"]')) return
    const tag = (event.target as HTMLElement | null)?.tagName
    if (tag === "INPUT" || tag === "SELECT" || tag === "TEXTAREA") return
    if (event.ctrlKey && !event.metaKey && !event.altKey && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
      // Ctrl+Up widens the Listen slice (or the playback filter), Ctrl+Down narrows it.
      event.preventDefault()
      const direction = event.key === "ArrowUp" ? 1 : -1
      if (live) setMonitorPrefs((p) => ({ ...p, sliceWidthHz: stepSliceWidth(p.sliceWidthHz, direction) }))
      else setMonitorPrefs((p) => ({ ...p, widthHz: stepWidth(p.widthHz, direction) }))
      return
    }
    if (event.ctrlKey || event.metaKey || event.altKey) return
    const key = event.key
    if (key === "ArrowUp" || key === "ArrowDown") {
      event.preventDefault()
      stepRef.current(key === "ArrowUp" ? 1 : -1)
    } else if (key === "Escape") {
      setSelectedRf(null)
    } else if (key === "ArrowLeft" || key === "ArrowRight") {
      event.preventDefault()
      const step = nudgeHz(event.shiftKey) * (key === "ArrowLeft" ? -1 : 1)
      // Moves the radio's dial when there is one, else the dial label. Quick
      // presses add up before the radio's new dial has been read back.
      const now = performance.now()
      const last = nudgeRef.current
      const base = last && now - last.at < 1500 ? last.khz : dialKhz
      const next = Number((base + step / 1000).toFixed(3))
      nudgeRef.current = { khz: next, at: now }
      void dialFromDigits(next)
    } else if (key === "Enter") {
      if (focus) void pickStation(focus, true, true)
    } else if (key === "l" || key === "L") {
      if (listener && !(mode === "offline" && player)) {
        setStatus("Listen plays audio captured on this computer. The listener only sends the waterfall and spots, so there is nothing to play here.")
      } else if (listenBlocked && !(mode === "offline" && player)) setStatus(listenBlocked)
      else toggleListen()
    } else if (key === "c" || key === "C") {
      void copyFocusCall()
    } else if (key === "r" || key === "R") {
      if (recordSeconds !== null) finishRecording()
      else if (live) startRecording()
      else if (listener) setStatus("Recording works on audio captured on this computer. To keep the listener's audio, record it where the listener runs.")
    } else if (key === " ") {
      event.preventDefault()
      if (mode === "offline" && player) togglePlay()
      else setWaterfall((view) => ({ ...view, paused: !view.paused }))
    } else if ((key === "PageUp" || key === "PageDown") && liveRing) {
      event.preventDefault()
      setAnchor((old) => scrolled(liveRing, waterfall.history, old, ((key === "PageUp" ? 1 : -1) * waterfall.history) / 2))
    } else if (key === "End" && liveRing) {
      event.preventDefault()
      setAnchor(null)
    } else if (key === "+" || key === "=") {
      setWaterfall((view) => ({ ...view, zoom: Math.min(maxZoom, view.zoom * 2) }))
    } else if (key === "-" || key === "_") {
      setWaterfall((view) => ({ ...view, zoom: Math.max(1, view.zoom / 2), centerHz: view.zoom <= 2 ? null : view.centerHz }))
    } else if (key === "f" || key === "F") {
      setWaterfall((view) => ({ ...view, fit: !view.fit, centerHz: null }))
    } else if (key === "[" || key === "]") {
      const index = bandButtons.findIndex((band) => band.name === currentBand)
      const next = bandButtons[(index < 0 ? 3 : index + (key === "]" ? 1 : -1) + bandButtons.length) % bandButtons.length]
      void goBand(next.name)
    } else if (key === "s" || key === "S") {
      setSettingsOpen((open) => !open)
    } else if (key === "b" || key === "B") {
      bookmarkHere()
    } else if (key === "w" || key === "W") {
      toggleWorked()
    } else if (key === "?") {
      setHelpOpen(true)
    }
  }
  useSyncRef(keyRef, handleKey)

  /** Follow a frequency. Live, the Listen slice goes there too, and Listen starts. */
  function followRf(rf: number) {
    setSelectedRf(rf)
    if (!live || listenBlocked) return
    // A different station: level it afresh rather than from the last one.
    if (sliceCenterRf === null || Math.abs(sliceCenterRf - rf) > 50) captureRef.current?.monitor?.restartLevel()
    setSliceRf(rf)
    setSliceAttached(true)
    setListening(true)
  }

  /** Listen on or off. Live with no slice yet, it starts on the followed station, else mid-view. */
  function toggleListen() {
    if (!listening && live && sliceRf === null) {
      if (followedRf !== null) {
        setSliceRf(followedRf)
        setSliceAttached(true)
      } else if (analysis) {
        const spec = analysis.spectrogram
        moveSlice(offsetHzInView(0.5, spec.freqMinHz, spec.binHz, spec.bins, shownView))
      }
    }
    setListening((on) => !on)
  }

  /** Follow a station, and tune the radio to it unless the operator set clicks to only follow. */
  async function pickStation(mark: StationMark, force = false, explicit = false) {
    followRf(mark.rfHz)
    tellLogger(mark.call, mark.rfHz / 1000)
    // Without a radio there is nothing to move: following it here is enough.
    if (!catConnected && !listener) return
    if (recordingOpen && !explicit) return
    if (prefs.click === "follow" && !force) return
    try {
      const rf = mark.rfHz
      setStatus(await tuneRadio(rf, rf / 1000, { pitchHz, sideband, dialReference, iq }, dialMap))
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not tune.")
    }
  }
  /** A double-click on a station: tune, and open it in FathomLogger if the operator set that. */
  async function doubleStation(mark: StationMark) {
    await pickStation(mark, true)
    if (prefs.doubleClick === "log" && mark.call && canPick) await pickToLogger(mark.call, mark.rfHz, Date.now(), mark.tail)
  }

  /** The same for a station the logger lists. */
  async function pickMarker(marker: BandMarker, double: boolean) {
    tellLogger(marker.call, marker.freq_hz / 1000)
    if (!double && prefs.click === "follow") {
      followRf(marker.freq_hz)
      return
    }
    await goBookmark(marker.freq_hz / 1000)
    if (double && prefs.doubleClick === "log" && canPick) await pickToLogger(marker.call, marker.freq_hz, Date.now(), "")
  }
  const rewound = liveRing && anchor !== null && liveRing.length ? shownLines(liveRing, waterfall.history, anchor) : null
  // The time of the top line, and how far back the oldest one is.
  const shownAt = liveRing && rewound?.back ? liveRing.time(liveRing.length - 1 - rewound.back) : null
  const newestAt = liveRing?.length ? liveRing.time(liveRing.length - 1) : 0
  // A new input has nothing to scroll back to.
  if (anchor !== null && shownAt === null) setAnchor(null)
  const listedSpots = sortSpots(limitSpots(filterSpots(spotRows, spotQuery), prefs), spotQuery)

  function shownKhz(offsetHz: number) {
    try {
      return spotKhz(shownDial * 1000, offsetHz, tune).toFixed(1)
    } catch {
      return "…"
    }
  }

  function spotRowKhz(spot: Spot) {
    if (typeof spot.rfHz === "number" && Number.isFinite(spot.rfHz)) return (spot.rfHz / 1000).toFixed(1)
    return spot.frequencyKhz.toFixed(1)
  }
  /** Right-click on a station or spot: tune, listen, copy, bookmark. */
  function openMenu(x: number, y: number, rf: number, call: string, tuneIt: () => void, heard?: { ms: number; copy: string }) {
    const khz = rf / 1000
    const canListen = Boolean((live && !listenBlocked) || (player && mode === "offline"))
    const items: MenuItem[] = [{ label: "Tune the radio here", hint: "Enter", onSelect: tuneIt }]
    if (canListen) {
      items.push({
        label: listening ? "Listen here (already on)" : "Listen here",
        hint: "L",
        onSelect: () => {
          followRf(rf)
          setListening(true)
        },
      })
    }
    if (call && heard && canPick) items.push({ label: "Send to FathomLogger", onSelect: () => void pickToLogger(call, rf, heard.ms, heard.copy) })
    if (call) items.push({ label: `Copy ${call}`, hint: "C", onSelect: () => void copyText(call, `Copied ${call}. Paste it into your logger.`) })
    items.push({ label: `Copy ${khz.toFixed(1)} kHz`, onSelect: () => void copyText(khz.toFixed(1), `Copied ${khz.toFixed(1)} kHz.`) })
    items.push({
      label: "Bookmark",
      hint: "B",
      onSelect: () => {
        setPrefs((old) => ({ ...old, bookmarks: addBookmark(old.bookmarks, khz, call) }))
        setStatus(`Bookmarked ${call ? `${call} at ` : ""}${khz.toFixed(1)} kHz. Rename it in Settings → Bookmarks.`)
      },
    })
    setMenu({ x, y, title: call ? `${call}  ${khz.toFixed(1)} kHz` : `${khz.toFixed(1)} kHz`, items })
  }

  /** The band that the listener draws in full. */
  function showBand(index: number) {
    postListener({ showBand: index })
    setListenerHealth((health) => health && { ...health, bands: health.bands?.map((band, n) => ({ ...band, shown: n === index })) })
  }

  /** Only live reception goes to the log. A recording is a replay. */
  const canPick = mode === "live" && (shell || listener)
  async function pickToLogger(call: string, rf: number, heardMs: number, copy: string) {
    setStatus(`Sending ${call} to FathomLogger`)
    setStatus(await sendPick({ call, rfHz: rf, heardMs, copy }, listener))
  }

  async function copyText(text: string, done: string) {
    try {
      await navigator.clipboard.writeText(text)
      setStatus(done)
    } catch {
      setStatus(`Could not reach the clipboard: ${text}`)
    }
  }

  function menuFromWaterfall(event: ReactMouseEvent<HTMLCanvasElement>) {
    event.preventDefault()
    if (!analysis) return
    const spec = analysis.spectrogram
    const rect = event.currentTarget.getBoundingClientRect()
    const hz = offsetHzInView((event.clientX - rect.left) / (rect.width || 1), spec.freqMinHz, spec.binHz, spec.bins, shownView)
    let rf: number
    try {
      rf = rfHz(shownDial * 1000, hz, tune)
    } catch {
      return
    }
    const hit = stationAt(marks, rf, 40)
    setSelectedRf(hit ? hit.rfHz : rf)
    const tuneIt = () => void (hit ? pickStation(hit, true, true) : clickOffset(hz, true))
    openMenu(event.clientX, event.clientY, hit ? hit.rfHz : rf, hit?.call ?? "", tuneIt, { ms: Date.now(), copy: "" })
  }

  function menuFromSpot(event: ReactMouseEvent, spot: TrackedSpot) {
    event.preventDefault()
    const rf = typeof spot.rfHz === "number" && Number.isFinite(spot.rfHz) ? spot.rfHz : spot.frequencyKhz * 1000
    if (typeof spot.rfHz === "number") setSelectedRf(spot.rfHz)
    openMenu(event.clientX, event.clientY, rf, spot.callsign, () => void clickSpot(spot, true), { ms: spot.seenAt, copy: spot.text })
  }

  function tuneFromClick(canvas: HTMLCanvasElement, clientX: number, shiftKey: boolean, force = false) {
    if (!analysis) return
    const spec = analysis.spectrogram
    const rect = canvas.getBoundingClientRect()
    const fraction = (clientX - rect.left) / (rect.width || 1)
    const hz = offsetHzInView(fraction, spec.freqMinHz, spec.binHz, spec.bins, shownView)
    if (shiftKey) {
      setWaterfall((view) => ({ ...view, centerHz: hz, zoom: Math.max(view.zoom, 2) }))
      return
    }
    void tuneAtHz(hz, force, force)
  }

  /** Tune to an audio offset: the station there if there is one, else the spot itself. */
  async function tuneAtHz(hz: number, force = false, double = false) {
    if (!analysis) return
    try {
      const rf = rfHz(shownDial * 1000, hz, tune)
      const hit = stationAt(marks, rf, 40)
      followRf(hit ? hit.rfHz : rf)
      // A click on a station's trace tunes the station, not the pixel.
      if (hit) {
        void (double ? doubleStation(hit) : pickStation(hit, force))
        return
      }
      if (prefs.click === "follow" && !force) return
    } catch {
      // The decoder is still loading: tune the pixel below.
    }
    void clickOffset(hz)
  }

  async function clickOffset(offsetHz: number, explicit = false) {
    if (!analysis) return
    if (recordingOpen && !explicit) return
    try {
      const rf = rfHz(shownDial * 1000, offsetHz, tune)
      const khz = spotKhz(shownDial * 1000, offsetHz, tune)
      // The displayed pitch uses the radio's resolved sideband. The listener
      // still stores "auto" when that is what the dropdown says.
      setStatus(await tuneRadio(rf, khz, { pitchHz, sideband, dialReference, iq }, dialMap))
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not tune.")
    }
  }

  async function clickSpot(spot: Spot, explicit = false) {
    if (recordingOpen && !explicit) {
      if (typeof spot.rfHz === "number") setSelectedRf(spot.rfHz)
      return
    }
    tellLogger(spot.callsign, (typeof spot.rfHz === "number" && Number.isFinite(spot.rfHz) ? spot.rfHz : spot.frequencyKhz * 1000) / 1000)
    // A spot keeps the RF it was heard on. Its audio offset only meant that
    // frequency under the dial it was copied on, which may have moved since.
    if (typeof spot.rfHz !== "number" || !Number.isFinite(spot.rfHz)) {
      await clickOffset(spot.frequencyHz, explicit)
      return
    }
    try {
      const rf = spot.rfHz
      setStatus(await tuneRadio(rf, rf / 1000, { pitchHz, sideband, dialReference, iq }, dialMap))
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not tune.")
    }
  }

  function pickSort(sort: SpotSort) {
    setSpotQuery((query) => ({
      ...query,
      sort,
      // Time starts newest first; the other columns start low to high.
      descending: query.sort === sort ? !query.descending : sort === "utc",
    }))
  }

  const sel = `${inputClass} bg-abyss`
  const spotsPx = SPOTS_WIDTH_PX[prefs.spotsWidth]
  const gridColumns =
    prefs.spotsSide === "left" ? `minmax(260px,${spotsPx}px) minmax(0,1fr)` : `minmax(0,1fr) minmax(260px,${spotsPx}px)`
  const inputLabel = listener ? "Listener input" : "Input"

  const waterfallPart = (
    <>
      {prefs.showSpectrum ? (
        <canvas
          ref={spectrumBox}
          style={{ height: prefs.spectrumPx }}
          className="w-full shrink-0 cursor-crosshair bg-abyss"
          title="Click to follow (or tune). Double-click always tunes. Shift-click centers the zoom. Right-click for more."
          onPointerDown={(event) => {
            pointerDownAt.current = { x: event.clientX, y: event.clientY }
          }}
          onClick={(event) => {
            if (event.detail > 1 || movedTooFar(pointerDownAt.current, event.clientX, event.clientY)) return
            tuneFromClick(event.currentTarget, event.clientX, event.shiftKey)
          }}
          onDoubleClick={(event) => {
            if (clickAction(prefs.click, 2, true) === "tune") tuneFromClick(event.currentTarget, event.clientX, false, true)
          }}
          onContextMenu={menuFromWaterfall}
        />
      ) : null}
      <div
        className="group relative h-1.5 shrink-0 cursor-ns-resize border-y border-line bg-panel hover:bg-amber/30"
        role="separator"
        aria-orientation="horizontal"
        aria-label="Spectrum and waterfall split"
        aria-valuenow={prefs.showSpectrum ? prefs.spectrumPx : 0}
        tabIndex={0}
        title="Drag to resize the spectrum; drag it all the way up to hide it. Double-click shows or hides it."
        onPointerDown={(event) => {
          event.currentTarget.setPointerCapture(event.pointerId)
          splitDrag.current = { y: event.clientY, height: prefs.showSpectrum ? prefs.spectrumPx : 0 }
        }}
        onPointerMove={(event) => {
          const drag = splitDrag.current
          if (!drag || !event.currentTarget.hasPointerCapture(event.pointerId)) return
          const height = drag.height + event.clientY - drag.y
          setPrefs((old) =>
            height < SPECTRUM_MIN_PX
              ? old.showSpectrum ? { ...old, showSpectrum: false } : old
              : { ...old, showSpectrum: true, spectrumPx: Math.round(Math.min(480, height)) },
          )
        }}
        onPointerUp={() => {
          splitDrag.current = null
        }}
        onDoubleClick={() => setPrefs((old) => ({ ...old, showSpectrum: !old.showSpectrum }))}
        onKeyDown={(event) => {
          if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return
          event.preventDefault()
          const step = event.key === "ArrowDown" ? 16 : -16
          setPrefs((old) => {
            const height = (old.showSpectrum ? old.spectrumPx : 0) + step
            return height < SPECTRUM_MIN_PX ? { ...old, showSpectrum: false } : { ...old, showSpectrum: true, spectrumPx: Math.min(480, height) }
          })
        }}
      />
      <div ref={onWheel} className="relative min-h-[200px] flex-1 bg-black lg:min-h-0">
        <canvas ref={waterfallGlRef} aria-hidden="true" className="pointer-events-none absolute inset-0 h-full w-full" style={{ visibility: "hidden" }} />
        <canvas
          ref={waterfallBox}
          className="absolute inset-0 h-full w-full cursor-crosshair"
          title="Click to follow (or tune). Double-click always tunes. Shift-click centers the zoom. Right-click for more."
          onPointerDown={(event) => {
            pointerDownAt.current = { x: event.clientX, y: event.clientY }
          }}
          onClick={(event) => {
            if (event.detail > 1 || movedTooFar(pointerDownAt.current, event.clientX, event.clientY)) return
            tuneFromClick(event.currentTarget, event.clientX, event.shiftKey)
          }}
          onDoubleClick={(event) => {
            if (clickAction(prefs.click, 2, true) === "tune") tuneFromClick(event.currentTarget, event.clientX, false, true)
          }}
          onContextMenu={menuFromWaterfall}
        />
        {player && analysis ? (
          <>
            <div
              className="pointer-events-none absolute inset-x-0 z-10 border-t-2 border-amber/90 shadow-[0_0_6px_rgba(240,162,2,0.8)]"
              style={{ top: `${(playSec / Math.max(player.seconds, 0.001)) * 100}%` }}
              data-testid="playhead"
            />
            <div
              className="absolute inset-y-0 left-0 z-10 w-3 cursor-ns-resize bg-white/5 hover:bg-amber/20"
              role="slider"
              aria-label="Playback position (drag)"
              aria-valuemin={0}
              aria-valuemax={Math.round(player.seconds)}
              aria-valuenow={Math.round(playSec)}
              title="Drag to move through the recording"
              onPointerDown={(event) => {
                event.currentTarget.setPointerCapture(event.pointerId)
                const rect = event.currentTarget.getBoundingClientRect()
                seekTo(((event.clientY - rect.top) / (rect.height || 1)) * player.seconds)
              }}
              onPointerMove={(event) => {
                if (!event.currentTarget.hasPointerCapture(event.pointerId)) return
                const rect = event.currentTarget.getBoundingClientRect()
                seekTo(((event.clientY - rect.top) / (rect.height || 1)) * player.seconds)
              }}
            />
          </>
        ) : null}
        {!analysis ? (
          <div className="absolute inset-0 flex items-center justify-center p-6" data-testid="empty-state">
            <div className="max-w-md rounded-lg border border-line bg-panel/90 p-5 text-sm text-ink/90 shadow-xl">
              {mode === "live" ? (
                <>
                  <p className="mb-2 font-semibold text-ink">{live ? "Listening…" : "Ready to listen"}</p>
                  <p className="mb-3 text-muted">
                    {live
                      ? "Stations appear here as soon as they are copied, usually within a few seconds."
                      : listener
                        ? "The listener is not sending audio yet. Check its input below."
                        : "Pick your radio's audio input above (or I/Q for an SDR) and press Start."}
                  </p>
                  {!live && !listener ? (
                    <Button onClick={() => void toggleMic()}>
                      <Radio size={16} />
                      Start
                    </Button>
                  ) : null}
                </>
              ) : (
                <>
                  <p className="mb-2 font-semibold text-ink">Decode a recording</p>
                  <p className="mb-3 text-muted">Drop a WAV, MP3, FLAC, or I/Q file anywhere here, or open one.</p>
                  <Button disabled={busy} onClick={() => fileRef.current?.click()}>
                    <Upload size={16} />
                    Open a recording
                  </Button>
                </>
              )}
              {!catConnected && !listener ? (
                <p className="mt-3 text-xs text-muted">
                  No radio connected.{" "}
                  <button type="button" className="min-h-6 text-amber underline" onClick={() => { setSettingsTab("radio"); setSettingsOpen(true) }}>
                    Open radio settings
                  </button>{" "}
                  to link the dial and enable click-to-tune.
                </p>
              ) : null}
            </div>
          </div>
        ) : null}
        <div className="pointer-events-none absolute inset-0" aria-hidden="true" data-testid="band-plan">
          {planLines.map(({ mark, left }) => (
            <div
              key={`${mark.kind}-${mark.khz}`}
              data-plan={mark.kind}
              className={`absolute inset-y-0 border-l ${
                mark.kind === "edge" ? "border-red-400/70" : mark.kind === "license" ? "border-dashed border-violet-300/50" : "border-dashed border-white/25"
              }`}
              style={{ left: `${left * 100}%` }}
              title={`${mark.title} · ${mark.khz.toFixed(1)} kHz`}
            >
              <span className="absolute bottom-1 left-1 whitespace-nowrap rounded bg-black/55 px-1 font-mono text-[9px] leading-3 text-white/70">
                {mark.label}
              </span>
            </div>
          ))}
        </div>
        {passband ? (
          <div
            className={`absolute inset-y-0 z-10 cursor-grab touch-none select-none border-x-2 ${
              listening ? "border-amber/90 bg-amber/15" : "border-white/55 bg-white/[0.07]"
            } ${boxDrag?.moved ? "cursor-grabbing" : ""}`}
            style={{ left: `${passband.left * 100}%`, width: `${(passband.right - passband.left) * 100}%` }}
            data-testid="listen-passband"
            data-slice={passband.slice ? "" : undefined}
            data-width={boxWidthHz}
            data-center={Math.round(passband.centerHz)}
            title={
              passband.slice
                ? "Listen slice. Drag it to hear another part of the band (the radio stays put), drag an edge to set the width, or turn the wheel over it."
                : "Tuned passband. Drag to retune, drag an edge to set the width, or turn the wheel over it."
            }
            onPointerDown={(event) => {
              if (event.button !== 0) return
              const hz = hzAtClientX(event.clientX)
              if (hz === null) return
              // Text selected on the page (a double-click selects words) would turn
              // this press into the browser's own drag, which cancels this one.
              window.getSelection()?.removeAllRanges()
              event.currentTarget.setPointerCapture(event.pointerId)
              setBoxDrag({ startX: event.clientX, grabHz: hz - passband.centerHz, centerHz: passband.centerHz, moved: false })
            }}
            onDragStart={(event) => event.preventDefault()}
            onPointerMove={(event) => {
              if (!boxDrag || !event.currentTarget.hasPointerCapture(event.pointerId)) return
              const moved = boxDrag.moved || Math.abs(event.clientX - boxDrag.startX) > 3
              const hz = hzAtClientX(event.clientX)
              if (!moved || hz === null) return
              setBoxDrag({ ...boxDrag, moved: true, centerHz: hz - boxDrag.grabHz })
              // The slice moves as it is dragged, so you hear where it is going.
              if (passband.slice) moveSlice(hz - boxDrag.grabHz)
            }}
            onPointerUp={(event) => {
              const drag = boxDrag
              setBoxDrag(null)
              if (!drag) return
              if (drag.moved) {
                if (!passband.slice) void tuneAtHz(drag.centerHz, true)
                return
              }
              // Pointer events carry no click count: the second press of a double-click is ignored here.
              const now = event.timeStamp
              const repeat = now - passbandUpAt.current < DOUBLE_CLICK_MS
              passbandUpAt.current = now
              if (!repeat && waterfallRef.current) tuneFromClick(waterfallRef.current, event.clientX, event.shiftKey)
            }}
            onPointerCancel={() => setBoxDrag(null)}
            onDoubleClick={(event) => {
              if (clickAction(prefs.click, 2, true) === "tune" && waterfallRef.current) tuneFromClick(waterfallRef.current, event.clientX, false, true)
            }}
            onContextMenu={(event) => {
              const canvas = waterfallRef.current
              if (canvas)
                menuFromWaterfall({
                  preventDefault: () => event.preventDefault(),
                  currentTarget: canvas,
                  clientX: event.clientX,
                  clientY: event.clientY,
                } as unknown as ReactMouseEvent<HTMLCanvasElement>)
            }}
          >
            <span className={`pointer-events-none absolute bottom-10 left-1/2 -translate-x-1/2 whitespace-nowrap rounded bg-black/70 px-1 font-mono text-[10px] leading-4 ${listening ? "text-amber" : "text-white/75"}`}>
              {boxWidthHz} Hz
            </span>
            {(["low", "high"] as const).map((side) => (
              <div
                key={side}
                className={`pointer-events-auto absolute inset-y-0 w-2 cursor-ew-resize hover:bg-amber/40 ${side === "low" ? "-left-1" : "-right-1"}`}
                role="slider"
                aria-label={`Listen ${passband.slice ? "slice" : "filter"} ${side === "low" ? "lower" : "upper"} edge`}
                aria-valuemin={passband.slice ? SLICE_MIN_HZ : 20}
                aria-valuemax={passband.slice ? SLICE_MAX_HZ : 700}
                aria-valuenow={boxWidthHz}
                title={
                  passband.slice
                    ? `Drag to set the slice width (${SLICE_MIN_HZ} to ${SLICE_MAX_HZ} Hz). The wheel over the slice steps it.`
                    : "Drag to set the Listen filter width (20 to 700 Hz). The wheel over the passband steps it."
                }
                onPointerDown={(event) => {
                  event.stopPropagation()
                  event.currentTarget.setPointerCapture(event.pointerId)
                }}
                onPointerUp={(event) => event.stopPropagation()}
                onPointerMove={(event) => {
                  if (!event.currentTarget.hasPointerCapture(event.pointerId)) return
                  const hz = hzAtClientX(event.clientX)
                  if (hz === null) return
                  if (passband.slice) {
                    const sliceWidthHz = clampSliceWidth(Math.abs(hz - passband.centerHz) * 2)
                    setMonitorPrefs((p) => (p.sliceWidthHz === sliceWidthHz ? p : { ...p, sliceWidthHz }))
                    return
                  }
                  const widthHz = widthFromEdge(passband.centerHz, hz)
                  setMonitorPrefs((p) => (p.widthHz === widthHz ? p : { ...p, widthHz }))
                }}
                onClick={(event) => event.stopPropagation()}
              />
            ))}
          </div>
        ) : null}
        <div className="pointer-events-none absolute inset-x-0 bottom-5 h-6" role="group" aria-label="Bookmarks">
          {bookmarkFlags.map(({ bookmark, left }) => (
            <button
              key={bookmark.khz}
              type="button"
              data-bookmark={bookmark.khz.toFixed(2)}
              className="pointer-events-auto absolute -translate-x-1/2 whitespace-nowrap rounded border border-emerald-400/80 bg-emerald-500/25 px-1.5 py-px font-mono text-[10px] leading-4 text-emerald-100 shadow"
              style={{ left: `${left * 100}%` }}
              title={`Bookmark ${bookmarkName(bookmark)} · ${bookmark.khz.toFixed(1)} kHz. Click to tune.`}
              onClick={() => void goBookmark(bookmark.khz)}
            >
              ⚑ {bookmarkName(bookmark)}
            </button>
          ))}
        </div>
        <div className="pointer-events-none absolute inset-x-0 bottom-11 h-6" role="group" aria-label="Pinned signals">
          {pinFlags.map(({ row, left }) => (
            <button
              key={`${row.id}-${row.rfHz}`}
              type="button"
              data-pin={(row.rfHz / 1000).toFixed(2)}
              className={`pointer-events-auto absolute -translate-x-1/2 whitespace-nowrap rounded border px-1.5 py-px font-mono text-[10px] leading-4 shadow ${row.gone ? "border-dashed border-sky-300 bg-black/75 text-sky-200" : "border-sky-400 bg-sky-500/25 text-sky-100"}`}
              style={{ left: `${left * 100}%` }}
              title={`Pinned · ${(row.rfHz / 1000).toFixed(1)} kHz${row.gone ? " · no signal now" : ""}. Click to follow.`}
              onClick={() => followRf(row.rfHz)}
              {...linking(row.rfHz)}
            >
              Pin {(row.rfHz / 1000).toFixed(1)}
            </button>
          ))}
        </div>
        {linkedAt !== null ? (
          <div className="pointer-events-none absolute inset-y-0 z-10 w-0 border-l-2 border-sky-300/90" style={{ left: `${linkedAt * 100}%` }} data-testid="linked-signal" />
        ) : null}
        {snrMarker ? (
          <div
            className="pointer-events-none absolute inset-y-0 z-10 border-x border-teal-300/60 bg-teal-300/5"
            style={{ left: `${snrMarker.left * 100}%`, width: `${(snrMarker.right - snrMarker.left) * 100}%` }}
            data-testid="snr-band"
            title="Measured by the SNR chart"
          />
        ) : null}
        {waterfall.snrChart ? (
          <SnrChart
            history={snrHistory}
            version={snrVersion}
            idle={!live ? (listener && mode === "live" ? "Measures this computer's own input. A listener sends its waterfall without the audio, so there is nothing to measure here." : "Start live input to measure.") : !snrBand ? (inputFormat.iq ? "Click a station's trace to measure it." : "Follow a station, or press Listen, to measure the Listen slice.") : undefined}
            onMark={() => {
              snrHistory.mark(Date.now())
              setSnrVersion(snrHistory.version)
            }}
            onClear={() => {
              snrHistory.clear()
              setSnrVersion(snrHistory.version)
            }}
            onClose={() => setWaterfall((view) => ({ ...view, snrChart: false }))}
          />
        ) : null}
        {bandMarkers.length ? (
          <BandMarkerLayer
            markers={unheard(bandMarkers, marks)}
            at={(hz) => placeRf(hz / 1000)}
            now={listedAt}
            top={68}
            onTune={(marker) => void pickMarker(marker, false)}
            onDouble={(marker) => void pickMarker(marker, true)}
            hint={`${prefs.click === "tune" ? "Click tunes." : "Click selects."} Double-click tunes${prefs.doubleClick === "log" && canPick ? " and opens it in FathomLogger" : ""}.`}
          />
        ) : null}
        {liveRing && liveRing.length > waterfall.history ? (
          <div className="absolute bottom-1 left-1 z-10 flex items-center gap-2 rounded bg-abyss/85 px-1 text-xs text-ink" role="group" aria-label="Waterfall rewind">
            {rewound && shownAt !== null ? (
              <>
                <span className="font-mono" data-testid="rewound">
                  {new Date(shownAt).toISOString().slice(11, 19)} UTC, {agoText(newestAt - shownAt)} ago
                </span>
                <input
                  type="range"
                  className="w-40"
                  aria-label="How far back the waterfall is"
                  min={-(liveRing.length - rewound.count)}
                  max={0}
                  value={-rewound.back}
                  onChange={(event) => setAnchor(scrolled(liveRing, waterfall.history, null, -Number(event.target.value)))}
                />
                <Button size="sm" title="Back to the newest line (End)" onClick={() => setAnchor(null)}>
                  Live
                </Button>
              </>
            ) : (
              <Button size="sm" variant="outline" title="Scroll the picture back (Page Up). Decoding goes on." onClick={() => setAnchor(scrolled(liveRing, waterfall.history, null, waterfall.history / 2))}>
                Rewind
              </Button>
            )}
          </div>
        ) : null}
        {clearHz !== null ? (
          <Button
            size="sm"
            variant="outline"
            className="absolute bottom-1 right-1 z-10 bg-abyss/85"
            data-testid="clear-frequency"
            title={`The nearest ${CLEAR_HZ} Hz without a signal for a minute or longer. Your receiver may not hear everyone, so listen and ask before you call. Click to tune.`}
            onClick={() => void goBookmark(clearHz / 1000)}
          >
            Clear {(clearHz / 1000).toFixed(1)}
          </Button>
        ) : null}
        <div ref={labelsRef} className="pointer-events-none absolute inset-x-0 top-0 h-16" role="group" aria-label="Stations on the band">
          {labels.map((label) => {
            const star = Boolean(label.mark.call && watched(label.mark.call, watchRules))
            const listed = loggerMarkOf(label.mark, bandMarkers)
            const status = label.mark.call ? statusOf(label.mark.call, label.mark.rfHz / 1000) : "unknown"
            return (
              <button
                key={label.mark.id}
                type="button"
                {...linking(label.mark.rfHz)}
                data-station={label.mark.call || undefined}
                data-watched={star || undefined}
                data-contest={status === "unknown" ? undefined : status}
                className={`pointer-events-auto absolute -translate-x-1/2 whitespace-nowrap rounded border px-1.5 py-px font-mono text-[11px] leading-4 shadow ${
                  focus?.id === label.mark.id
                    ? "border-amber bg-amber text-abyss"
                    : star
                      ? "border-pink-400 bg-pink-500/25 font-semibold text-pink-200"
                      : status === "mult"
                        ? "border-rose-400 bg-rose-500/25 font-bold text-rose-200"
                        : status === "dupe"
                          ? "border-line bg-abyss/60 text-ink/40 line-through"
                          : status === "unconfirmed"
                            ? "border-sky-400 bg-sky-500/20 text-sky-200"
                          : label.mark.confirmed
                        ? "border-amber/70 bg-abyss/85 font-semibold text-amber"
                        : "border-line bg-abyss/75 text-ink/80"
                }`}
                style={{ left: `${label.left * 100}%`, top: `${4 + label.row * 20}px` }}
                title={`${label.mark.call || "Call not copied yet"} · ${(label.mark.rfHz / 1000).toFixed(1)} kHz · ${label.mark.wpm.toFixed(0)} WPM · ${label.mark.snrDb.toFixed(0)} dB${star ? " · on your watch list" : ""}${status === "unknown" ? "" : ` · ${describeStatus(status)}`}${listed?.note ? ` · ${listed.note}` : ""}${label.mark.doing ? ` · ${DOING[label.mark.doing]}` : ""}${label.mark.tail ? `\n${label.mark.tail}` : ""}`}
                onClick={(event) => {
                  if (event.detail > 1) return
                  // Shift-click centers the zoom on the station, as it does on the waterfall.
                  if (event.shiftKey) {
                    centerOnRf(label.mark.rfHz)
                    return
                  }
                  void pickStation(label.mark)
                }}
                onDoubleClick={() => {
                  if (clickAction(prefs.click, 2, true) === "tune") void doubleStation(label.mark)
                }}
              >
                {star ? "★ " : listed ? standingMark(listed) : ""}
                {label.mark.call || "?"}
                {label.detail ? <span className="ml-1 text-[10px] font-normal opacity-80">{label.detail}</span> : null}
                {label.mark.doing ? <span className="ml-1 text-[9px] opacity-80"> {label.mark.doing}</span> : null}
              </button>
            )
          })}
        </div>
      </div>
      {prefs.occupancy && edges ? <OccupancyStrip occupancy={occupancy} leftHz={edges.left} rightHz={edges.right} widthHz={CLEAR_HZ} taken={reportedHz} onTune={(hz) => void goBookmark(hz / 1000)} /> : null}
      <div className="relative h-6 border-t border-line text-[10px] text-muted" role="img" aria-label="Frequency scale, kHz">
        {cwShade ? (
          <div
            className="pointer-events-none absolute inset-y-0 border-x border-emerald-400/50 bg-emerald-500/15"
            style={{ left: `${cwShade.left * 100}%`, width: `${(cwShade.right - cwShade.left) * 100}%` }}
            data-testid="cw-segment"
            title={`CW segment ${cwShade.lowKhz.toFixed(1)} to ${cwShade.highKhz.toFixed(1)} kHz`}
          >
            <span className="absolute -top-px left-0 h-0.5 w-full bg-emerald-400/80" />
            <span className="absolute bottom-0 right-1 font-mono text-[9px] leading-3 text-foam">CW</span>
          </div>
        ) : null}
        {ticks.map((tick, index) => (
          <span key={tick.left} className="absolute top-1 -translate-x-1/2 whitespace-nowrap font-mono" style={{ left: tick.left }}>
            {tick.label}
            {/* The unit once, on the last label. */}
            {index === ticks.length - 1 ? " kHz" : ""}
          </span>
        ))}
      </div>
      {prefs.otherBands && mode === "live" && bandList.length > 1 ? (
        <BandStrips pictures={otherBands} bands={bandList.filter((band) => !band.shown)} spots={spotRows} palette={paletteLut} onShow={showBand} />
      ) : null}
      {player && mode === "offline" ? (
        <div className="flex items-center gap-3 border-t border-line px-3 py-1.5 text-xs text-muted" role="group" aria-label="Playback">
          <Button size="sm" variant={playing ? "default" : "outline"} aria-label={playing ? "Pause" : "Play"} title="Play or pause the recording (Space)" onClick={togglePlay}>
            {playing ? <Pause size={14} /> : <Play size={14} />}
            {playing ? "Pause" : "Play"}
          </Button>
          <input
            type="range"
            className="min-w-0 flex-1"
            min="0"
            max={player.seconds}
            step="0.1"
            aria-label="Playback position"
            value={playSec}
            onChange={(event) => seekTo(Number(event.target.value))}
          />
          <span className="font-mono" data-testid="play-clock">
            {formatClock(playSec)} / {formatClock(player.seconds)}
          </span>
          <Button
            size="sm"
            variant={loopPlay ? "default" : "outline"}
            aria-pressed={loopPlay}
            title="Start again from the top when the recording ends"
            onClick={() => setLoopPlay((on) => !on)}
          >
            Loop
          </Button>
          {fileInfo ? (
            <Button
              size="sm"
              variant={showFileInfo ? "default" : "outline"}
              aria-pressed={showFileInfo}
              title="Format and station tags of this recording"
              onClick={() => setShowFileInfo((on) => !on)}
            >
              File info
            </Button>
          ) : null}
          <span className="hidden xl:inline">
            {player.recording.iq
              ? focus
                ? "Playing the followed station"
                : "Follow a station to hear it"
              : listening && focus
                ? "Playing the followed station only"
                : "Press L to hear only the followed station"}
          </span>
        </div>
      ) : null}
      {player && mode === "offline" && showFileInfo && fileInfo ? (
        <dl
          className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-0.5 border-t border-line px-3 py-2 text-xs text-muted sm:grid-cols-[auto_1fr_auto_1fr]"
          aria-label="Recording info"
          data-testid="file-info"
        >
          <dt>File</dt>
          <dd className="truncate font-mono text-ink">{fileInfo.name}</dd>
          <dt>Length</dt>
          <dd className="font-mono text-ink">
            {formatClock(fileInfo.seconds)} · {(fileInfo.bytes / 1_048_576).toFixed(1)} MB
          </dd>
          <dt>Format</dt>
          <dd className="font-mono text-ink">
            {fileInfo.sampleRate / 1000} kHz · {fileInfo.bits}-bit · {fileInfo.channels === 2 ? "stereo" : "mono"}
          </dd>
          <dt>Holds</dt>
          <dd className="text-ink">{player.recording.iq ? "I/Q (left I, right Q)" : "receiver audio"}</dd>
          {fileInfo.tags.CALL ? (
            <>
              <dt>Call</dt>
              <dd className="font-mono text-ink">{fileInfo.tags.CALL}</dd>
            </>
          ) : null}
          {fileInfo.tags.QTH ? (
            <>
              <dt>QTH</dt>
              <dd className="font-mono text-ink">{fileInfo.tags.QTH}</dd>
            </>
          ) : null}
          {fileInfo.tags.QRG ? (
            <>
              <dt>{player.recording.iq ? "Centre" : "Dial"}</dt>
              <dd className="font-mono text-ink">{fileInfo.tags.QRG} kHz</dd>
            </>
          ) : null}
          {fileInfo.tags.ICRD ? (
            <>
              <dt>Recorded</dt>
              <dd className="font-mono text-ink">{fileInfo.tags.ICRD.replace("T", " ")}</dd>
            </>
          ) : null}
          {fileInfo.tags.ISFT ? (
            <>
              <dt>By</dt>
              <dd className="text-ink">{fileInfo.tags.ISFT}</dd>
            </>
          ) : null}
        </dl>
      ) : null}
    </>
  )
  const tunedPart = (
      <section aria-label="Tuned station" className="relative min-h-24 border-t border-line bg-panel/70 px-4 py-3">
        <div className="float-right ml-4 flex flex-wrap items-center justify-end gap-2 text-xs text-muted">
          {focus?.call ? (
            <Button variant="outline" size="sm" title="Copy the call for your logger (C)" onClick={() => void copyFocusCall()}>
              Copy call
            </Button>
          ) : null}
          {focus?.call && canPick ? (
            <Button variant="outline" size="sm" title="Open this station in FathomLogger for review. Nothing is logged until you save it there." onClick={() => void pickToLogger(focus.call, focus.rfHz, Date.now(), focusCopy)}>
              Send to Logger
            </Button>
          ) : null}
          {focus && (catConnected || listener) ? (
            <Button variant="outline" size="sm" title="Tune the radio to this station (Enter)" onClick={() => void pickStation(focus, true, true)}>
              Tune
            </Button>
          ) : null}
          {(live && !listenBlocked) || (player && mode === "offline") ? (
            <div className="flex items-center gap-2" role="group" aria-label="Listen">
              <Button
                size="sm"
                variant={listening ? "default" : "outline"}
                aria-pressed={listening}
                title={
                  live
                    ? "Hear the slice of the band under the Listen box, at the CW pitch. Following a station moves the slice there (L)"
                    : "Hear the followed station through a narrow filter (L)"
                }
                onClick={toggleListen}
              >
                {listening ? "Listening" : "Listen"}
              </Button>
              {live ? (
                <>
                  <span className="font-mono" data-testid="listen-at">
                    {sliceCenterRf !== null ? `slice ${(sliceCenterRf / 1000).toFixed(2)} kHz` : "no slice"}
                  </span>
                  <input
                    type="range"
                    min={SLICE_MIN_HZ}
                    max={SLICE_MAX_HZ}
                    step="10"
                    className="w-28"
                    aria-label="Listen slice width"
                    title={`Slice width, ${SLICE_MIN_HZ} to ${SLICE_MAX_HZ} Hz. Ctrl+Up / Ctrl+Down, the wheel over the slice, or its edges on the waterfall set it too.`}
                    value={monitorPrefs.sliceWidthHz}
                    onChange={(event) => setMonitorPrefs((p) => ({ ...p, sliceWidthHz: clampSliceWidth(Number(event.target.value)) }))}
                  />
                  <span className="w-14 font-mono" data-testid="slice-width">
                    {monitorPrefs.sliceWidthHz} Hz
                  </span>
                </>
              ) : (
                <span className="font-mono" data-testid="listen-at">
                  pitch {monitorHz} Hz
                </span>
              )}
              {live ? null : (
              <select
                className={sel}
                aria-label="Listen filter width"
                title="Listen filter width. Ctrl+Up / Ctrl+Down, the mouse wheel over the passband, or its edges on the waterfall set any width from 20 to 700 Hz."
                value={monitorPrefs.widthHz}
                onChange={(event) => setMonitorPrefs((p) => ({ ...p, widthHz: Number(event.target.value) }))}
              >
                {[...MONITOR_WIDTHS, ...((MONITOR_WIDTHS as readonly number[]).includes(monitorPrefs.widthHz) ? [] : [monitorPrefs.widthHz])]
                  .sort((a, b) => (a || 1e9) - (b || 1e9))
                  .map((width) => (
                    <option key={width} value={width}>
                      {width ? `${width} Hz` : "Wide (700 Hz)"}
                    </option>
                  ))}
              </select>
              )}
              <label
                className="flex items-center gap-1"
                title="Level the station so loud and weak signals sound alike. Holds through the gaps, so the noise does not pump."
              >
                <input
                  type="checkbox"
                  aria-label="Listen AGC"
                  checked={monitorPrefs.agc}
                  onChange={(event) => setMonitorPrefs((p) => ({ ...p, agc: event.target.checked }))}
                />
                AGC
              </label>
              <input
                type="range"
                min="0"
                max="1"
                step="0.05"
                className="w-24"
                aria-label="Listen volume"
                value={monitorPrefs.volume}
                onChange={(event) => setMonitorPrefs((p) => ({ ...p, volume: Number(event.target.value) }))}
              />
            </div>
          ) : null}
        </div>
        {focus ? (
          <>
            <div className="flex flex-wrap items-baseline gap-x-4 gap-y-1">
              <span className="font-mono text-xl font-semibold tracking-wide text-amber">
                {focus.call && watched(focus.call, watchRules) ? "★ " : ""}
                {focus.call || "No call yet"}
              </span>
              <span className="font-mono text-sm text-ink">{(focus.rfHz / 1000).toFixed(1)} kHz</span>
              <span className="font-mono text-xs text-muted">
                {focus.wpm.toFixed(0)} WPM · {focus.snrDb.toFixed(0)} dB{focus.doing ? ` · ${DOING[focus.doing]}` : ""}
                {focus.call ? <span title="How far the call can be trusted"> · {trustText(focus.call, focusCopy, focus.confirmed, master)}</span> : null}
              </span>
              {focus.call && statusOf(focus.call, focus.rfHz / 1000) !== "unknown" ? (
                <span
                  className={`rounded px-1.5 text-xs ${
                    statusOf(focus.call, focus.rfHz / 1000) === "mult"
                      ? "bg-rose-500/25 font-bold text-rose-300"
                      : statusOf(focus.call, focus.rfHz / 1000) === "dupe"
                        ? "bg-white/5 text-muted"
                        : "bg-emerald-500/20 text-emerald-300"
                  }`}
                  data-testid="contest-status"
                >
                  {describeStatus(statusOf(focus.call, focus.rfHz / 1000))}
                </span>
              ) : null}
            </div>
            {focusSplit ? (
              <p className="mt-1 text-sm" role="status" data-testid="split">
                {splitText(focusSplit)}
                {whereToCall(focusSplit) !== null ? <span className="text-muted"> Call near {((focus.rfHz + whereToCall(focusSplit)!) / 1000).toFixed(1)} kHz.</span> : null}
              </p>
            ) : null}
            <p
              className="mt-2 max-h-24 overflow-auto font-mono leading-relaxed text-foam"
              style={{ fontSize: `${prefs.copyPx + 2}px` }}
              data-testid="tuned-copy"
            >
              {focusCopy
                ? withStarts(markCopy(focusCopy, focusCalls)).flatMap(({ start, ...segment }, index) => {
                    const colour =
                      segment.kind === "call"
                        ? "font-semibold text-amber"
                        : segment.kind === "cue"
                          ? "text-sky-300"
                          : segment.kind === "report"
                            ? "text-pink-300"
                            : ""
                    // Each word is clickable: a call goes to the logger, a report or serial to the clipboard.
                    let at = start
                    return segment.text.split(/(\s+)/).map((piece, n) => {
                      const from = at
                      at += piece.length
                      return !piece || /^\s+$/.test(piece) ? (
                        piece
                      ) : (
                        <span
                          key={`${index}-${n}`}
                          role="button"
                          tabIndex={-1}
                          data-ahead={from >= heardLength ? "" : undefined}
                          data-unsure={focusUnsure.has(piece.toUpperCase()) ? "" : undefined}
                          className={`cursor-pointer rounded hover:bg-white/10 ${colour} ${
                            from >= heardLength ? "opacity-35" : focusUnsure.has(piece.toUpperCase()) ? "text-muted" : ""
                          }`}
                          title={
                            looksLikeCall(piece)
                              ? `${focusUnsure.has(piece.toUpperCase()) ? `${UNSURE_TITLE}. ` : ""}Send this call to your logger (and copy it)`
                              : `Copy ${uncut(piece)} for the exchange`
                          }
                          onClick={() => void takeWord(piece, focus.rfHz / 1000)}
                        >
                          {piece}
                        </span>
                      )
                    })
                  })
                : "…"}
            </p>
            {doubts.length ? (
              <div className="mt-2 text-xs text-muted" data-testid="alternatives">
                {doubts.map(({ word, others }) => (
                  <p key={word}>
                    <span className="font-mono">{word}</span> may be{" "}
                    {others.map((other, n) => (
                      <span key={other.call}>{n ? ", " : ""}
                        <button type="button" className="font-mono text-ink underline" title={`${alternativeText(other)}. Send it to your logger (and copy it)`} onClick={() => void takeWord(other.call, focus.rfHz / 1000)}>{other.call}</button>{" "}
                        ({alternativeText(other)})
                      </span>
                    ))}
                  </p>
                ))}
              </div>
            ) : null}
            {mode === "offline" ? (
              <div className="mt-2">
                <button type="button" className="text-xs text-muted underline hover:text-ink" aria-expanded={talkOpen} onClick={() => setTalkOpen(!talkOpen)}>Conversation</button>
                {talkOpen ? (twoSides(talk) ? <ConversationView overs={talk} clock={(ms) => fileClock(ms / 1000)} /> : <p className="text-sm text-muted">No other station was copied in contact with this one.</p>) : null}
              </div>
            ) : null}
          </>
        ) : (
          <p className="text-sm text-muted">
            {marks.length
              ? "Click a trace or a call, or press ↑ / ↓, to follow one station here. Press ? for every key."
              : "Stations show up here, and on the waterfall, as soon as they are copied."}
          </p>
        )}
      </section>
  )
  const waterfallPane = (
    <section className="flex min-h-[320px] min-w-0 flex-col border-b border-line lg:border-b-0">
      {waterfallPart}
      {tunedPart}
    </section>
  )

  const spotsPart = (
    <>
      <div className="flex flex-wrap items-center gap-2 border-b border-line px-3 py-2 text-xs text-muted">
        <span className="tracking-[0.16em]">SPOTS</span>
        <span className="font-mono text-[11px]" data-testid="spot-count">
          {listedSpots.length}
          {listedSpots.length !== spotRows.length ? `/${spotRows.length}` : ""}
        </span>
        <input
          className="h-7 w-20 rounded-md border border-line bg-abyss px-2 font-mono text-ink"
          placeholder="Search call"
          aria-label="Find a call"
          value={spotQuery.call}
          onChange={(event) => setSpotQuery((query) => ({ ...query, call: event.target.value }))}
        />
        <select
          className="h-7 rounded-md border border-line bg-abyss px-2 text-ink"
          aria-label="Band filter"
          value={spotQuery.band}
          onChange={(event) => setSpotQuery((query) => ({ ...query, band: event.target.value }))}
        >
          <option value="">All bands</option>
          {BANDS.map((band) => (
            <option key={band.name} value={band.name}>
              {band.name} m
            </option>
          ))}
        </select>
        <select
          className="h-7 rounded-md border border-line bg-abyss px-2 text-ink"
          aria-label="Confirmed filter"
          title={`Confirmed = copied ${copies} time${copies === 1 ? "" : "s"}`}
          value={spotQuery.validity}
          onChange={(event) => setSpotQuery((query) => ({ ...query, validity: event.target.value as SpotQuery["validity"] }))}
        >
          <option value="all">All spots</option>
          <option value="confirmed">Confirmed</option>
          <option value="unconfirmed">Unconfirmed</option>
        </select>
        <label className="flex min-h-8 items-center gap-1" title="Only stations calling CQ or TEST">
          <input type="checkbox" checked={prefs.cqOnly} onChange={(event) => setPref("cqOnly", event.target.checked)} />
          CQ only
        </label>
        <div className="ml-auto flex flex-wrap justify-end gap-1">
          {clearedSpots ? (
            <Button
              variant="outline"
              size="sm"
              title="Put the cleared spots back"
              onClick={() => {
                for (const row of clearedSpots) hiddenSpots.current.delete(spotKey(row))
                setSpotRows((rows) => [...clearedSpots.filter((old) => !rows.some((row) => spotKey(row) === spotKey(old))), ...rows])
                setClearedSpots(null)
                setStatus(`Restored ${clearedSpots.length} spot${clearedSpots.length === 1 ? "" : "s"}.`)
              }}
            >
              Undo clear
            </Button>
          ) : (
            <Button
              variant="outline"
              size="sm"
              title="Empty the spot list. Calls already heard stay hidden until they are heard again on a new frequency."
              disabled={!spotRows.length}
              onClick={() => {
                hideSpots(spotRows, hiddenSpots.current)
                setClearedSpots(spotRows)
                setSpotRows([])
                setStatus(`Cleared ${spotRows.length} spot${spotRows.length === 1 ? "" : "s"}. Undo clear brings them back.`)
              }}
            >
              Clear spots
            </Button>
          )}
          <Button variant="outline" size="sm" title="Download the listed spots as a CSV file" onClick={() => downloadText("fathom-spots.csv", spotsToCsv(listedSpots), "text/csv")}>
            Export CSV
          </Button>
          <Button
            variant="outline"
            size="sm"
            title="Download the listed spots as heard (SWL) ADIF records, not contacts"
            onClick={() => downloadText("fathom-spots.adi", spotsToAdif(listedSpots, utcDate()), "application/octet-stream")}
          >
            Export heard list (ADIF)
          </Button>
        </div>
      </div>
      <div className="min-h-48 max-h-[45vh] overflow-auto lg:max-h-none lg:min-h-0 lg:flex-1">
        <table className="w-full text-left text-sm">
          <thead className="sticky top-0 bg-abyss text-[10px] tracking-wide text-muted">
            <tr>
              <SpotHead
                label={mode === "offline" ? "Time" : "UTC"}
                hint={mode === "offline" ? "Where in the recording the call was last copied (minutes:seconds)" : "Time last heard, UTC"}
                sort="utc"
                query={spotQuery}
                onSort={pickSort}
              />
              <SpotHead label="Call" sort="call" query={spotQuery} onSort={pickSort} />
              <SpotHead label="kHz" hint="The station's frequency" sort="khz" query={spotQuery} onSort={pickSort} />
              <SpotHead label="WPM" hint="Sending speed, words per minute" sort="wpm" query={spotQuery} onSort={pickSort} />
              <SpotHead label="SNR" hint="Signal over the noise, dB" sort="db" query={spotQuery} onSort={pickSort} />
            </tr>
          </thead>
          <tbody>
            {listedSpots.map((spot, index) => {
              const star = Boolean(watched(spot.callsign, watchRules))
              const status = statusOf(spot.callsign, spot.frequencyKhz)
              return (
                <tr
                  key={`${spot.timeUtc}-${spot.callsign}-${spot.frequencyHz}-${index}`}
                  data-spot-row={index}
                  tabIndex={index === Math.min(spotRowFocus, listedSpots.length - 1) ? 0 : -1}
                  aria-label={`${spot.callsign} ${spotRowKhz(spot)} kHz, ${spot.wpm.toFixed(0)} WPM, ${spot.snrDb.toFixed(0)} dB SNR, ${mode === "offline" ? `at ${spot.timeUtc} in the recording` : `${spot.timeUtc} UTC`}${spot.confirmed ? "" : ", unconfirmed"}`}
                  onFocus={() => setSpotRowFocus(index)}
                  onKeyDown={(event) => {
                    // Up/Down move between rows, Home/End jump; Enter tunes, Space follows.
                    const rows = listedSpots.length
                    let next = -1
                    if (event.key === "ArrowDown") next = Math.min(rows - 1, index + 1)
                    else if (event.key === "ArrowUp") next = Math.max(0, index - 1)
                    else if (event.key === "Home") next = 0
                    else if (event.key === "End") next = rows - 1
                    if (next >= 0) {
                      event.preventDefault()
                      event.stopPropagation()
                      const body = event.currentTarget.parentElement
                      body?.querySelector<HTMLElement>(`[data-spot-row="${next}"]`)?.focus()
                      return
                    }
                    if (event.key === "Enter") {
                      event.preventDefault()
                      event.stopPropagation()
                      void clickSpot(spot, true)
                    } else if (event.key === " ") {
                      event.preventDefault()
                      event.stopPropagation()
                      if (typeof spot.rfHz === "number") followRf(spot.rfHz)
                      tellLogger(spot.callsign, spot.frequencyKhz)
                    }
                  }}
                  className={`cursor-pointer border-t border-line/70 hover:bg-panel focus:outline-none focus-visible:bg-panel focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-amber ${spot.confirmed ? "" : "text-muted"} ${star ? "bg-pink-500/10" : ""}`}
                  title={
                    spot.confirmed
                      ? prefs.click === "follow"
                        ? "Double-click to tune the radio to this spot"
                        : "Tune the radio to this spot"
                      : `Unconfirmed, ${spot.copies ?? 0} of ${spot.copiesNeeded ?? copies} copies`
                  }
                  onClick={(event) => {
                    const action = clickAction(prefs.click, event.detail, false)
                    if (action === "tune") void clickSpot(spot)
                    else if (action === "follow") {
                      if (typeof spot.rfHz === "number") followRf(spot.rfHz)
                      tellLogger(spot.callsign, spot.frequencyKhz)
                    }
                  }}
                  onDoubleClick={() => {
                    if (clickAction(prefs.click, 2, true) === "tune") void clickSpot(spot)
                    if (prefs.doubleClick === "log" && canPick) void pickToLogger(spot.callsign, spotRfHz(spot), spot.seenAt, spot.text)
                  }}
                  data-linked={linked(spot.rfHz) || undefined}
                  {...linking(spot.rfHz)}
                  onContextMenu={(event) => menuFromSpot(event, spot)}
                >
                  <td className="px-3 py-1.5 font-mono text-xs text-muted">{spot.timeUtc}</td>
                  <td
                    className={`px-3 py-1.5 font-mono ${star ? "font-semibold text-pink-300" : spot.confirmed ? "text-amber" : "text-muted"}`}
                    data-contest={status === "unknown" ? undefined : status}
                  >
                    {star ? "★ " : ""}
                    <span className={STATUS_CLASS[status]} title={describeStatus(status) || undefined}>
                      {spot.callsign}
                    </span>
                    {status === "mult" ? <span className="ml-1 text-[9px] font-bold text-rose-400">MULT</span> : null}
                    <ActivityTag spot={spot} />
                    {spot.confirmed ? null : <span className="ml-2 text-[10px] uppercase tracking-wide"> unconfirmed</span>}
                  </td>
                  <td className="px-3 py-1.5 font-mono">{spotRowKhz(spot)}</td>
                  <td className="px-3 py-1.5 font-mono">{spot.wpm.toFixed(0)}</td>
                  <td className="px-3 py-1.5 font-mono">{spot.snrDb.toFixed(0)}</td>
                </tr>
              )
            })}
            {!listedSpots.length ? (
              <tr>
                <td className="px-3 py-6 text-sm text-muted" colSpan={5}>
                  {hideCopy ? "Hidden: this entry is unassisted." : spotRows.length
                    ? "No spot matches your filters. Clear the call box, or loosen CQ only and the limits in Settings → Spots."
                    : "No spots yet. A call stays dim until it has been copied enough times near the same frequency."}
                </td>
              </tr>
            ) : null}
          </tbody>
        </table>
      </div>
    </>
  )
  const copyPart = (
        <>
          <div className="flex items-center gap-2 border-t border-line px-3 py-2 text-xs text-muted">
            <span className="tracking-[0.16em]">DECODED TEXT</span>
            <Button
              size="sm"
              variant="outline"
              className="lg:hidden"
              aria-expanded={copyNarrowOpen}
              onClick={() => setCopyNarrowOpen((open) => !open)}
            >
              {copyNarrowOpen ? "Hide" : "Show"}
            </Button>
            <Button size="sm" variant={copyPaused ? "default" : "outline"} onClick={() => setCopyPaused((paused) => !paused)}>
              {copyPaused ? "Resume copy" : "Pause copy"}
            </Button>
            <Button size="sm" variant="outline" onClick={() => setCopyRows((rows) => clearCopy(rows))}>
              Clear copy
            </Button>
          </div>
          <div className={`max-h-80 space-y-3 overflow-auto px-4 py-3 lg:block lg:max-h-72 ${copyNarrowOpen ? "" : "hidden"}`} data-testid="copy-cards">
            {copyRows.map((channel) => {
              const mark = channel.gone ? undefined : marks.find((candidate) => candidate.id === channel.id)
              const call = mark?.call
              return (
                <article
                  key={channel.gone ? `gone-${channel.rfHz}` : channel.id}
                  data-linked={linked(channel.rfHz) || undefined}
                  className={`cursor-pointer rounded-md border bg-panel p-3 ${linked(channel.rfHz) ? "ring-1 ring-sky-300" : ""} ${!channel.gone && focus?.id === channel.id ? "border-amber" : "border-line"}`}
                  {...linking(channel.rfHz)}
                  onClick={() => {
                    if (Number.isFinite(channel.rfHz)) followRf(channel.rfHz)
                  }}
                >
                  <div className="flex flex-wrap items-center gap-3 font-mono text-xs text-muted">
                    {call ? <span className="font-semibold text-amber">{call}</span> : null}
                    {mark?.doing ? <span className={mark.doing === "CQ" ? "font-semibold text-sky-500" : "text-muted"} title={DOING[mark.doing]}>{mark.doing}</span> : null}
                    <span title="On the air, and in the audio">
                      {channel.gone ? (channel.rfHz / 1000).toFixed(1) : shownKhz(channel.frequencyHz)} kHz
                      {channel.gone || inputFormat.iq ? "" : ` · ${channel.frequencyHz.toFixed(0)} Hz`}
                    </span>
                    {channel.gone ? <span>no signal now</span> : null}
                    <span>{channel.wpm.toFixed(0)} WPM</span>
                    <span>{channel.snrDb.toFixed(0)} dB</span>
                    <button
                      className="rounded border border-line px-2 py-0.5 text-[10px] tracking-wide"
                      type="button"
                      onClick={(event) => {
                        event.stopPropagation()
                        setCopyRows((rows) => toggleLock(rows, channel.id))
                      }}
                    >
                      {channel.locked ? "Locked" : "Follow"}
                    </button>
                    {(
                      [
                        [channel.pinned ? "Unpin" : "Pin", channel.pinned ? "Let this row go with its signal" : "Keep this row when the signal goes or you retune", () => setCopyRows((rows) => togglePin(rows, channel))],
                        ["Copy", "Copy this text", () => void copyText(rowText(channel), "Copied the text.")],
                        ["Delete", "Remove this row. A new signal here starts a new one", () => {
                          if (!channel.gone) setDeletedCopy((rows) => [...rows, { id: channel.id, rfHz: channel.rfHz }])
                          setCopyRows((rows) => deleteRow(rows, channel))
                          setLinkedRf(null)
                        }],
                      ] as [string, string, () => void][]
                    ).map(([label, title, act]) => (
                      <button
                        key={label}
                        className="rounded border border-line px-2 py-0.5 text-[10px] tracking-wide"
                        type="button"
                        title={title}
                        onClick={(event) => {
                          event.stopPropagation()
                          act()
                        }}
                      >
                        {label}
                      </button>
                    ))}
                  </div>
                  <p className="mt-2 font-mono leading-relaxed text-foam" style={{ fontSize: `${prefs.copyPx}px` }}>
                    {channel.before ? <span className="text-muted">{channel.before} … </span> : null}
                    {channel.text
                      ? copyPieces(channel.text, confirmedCalls).map((piece, n) =>
                          piece.unsure ? (
                            <span key={n} className="text-muted" data-unsure="" title={UNSURE_TITLE}>
                              {piece.text}
                            </span>
                          ) : (
                            markCopy(piece.text, call ? [call] : []).map((part, m) =>
                              part.kind === "call" || part.kind === "cue" ? (
                                <span key={`${n}-${m}`} className={part.kind === "call" ? "font-semibold text-amber" : "text-sky-500"}>
                                  {part.text}
                                </span>
                              ) : (
                                part.text
                              ),
                            )
                          ),
                        )
                      : "…"}
                  </p>
                </article>
              )
            })}
          </div>
        </>
  )
  const spotsPane = (
    <aside className={`order-first flex min-w-0 flex-col border-b lg:order-none lg:min-h-0 lg:border-b-0 ${prefs.spotsSide === "left" ? "lg:border-r" : "lg:border-l"} border-line`}>
      {spotsPart}
      {prefs.showCopy ? copyPart : null}
    </aside>
  )

  const backupRef = useRef<HTMLInputElement>(null)
  const [backupNote, setBackupNote] = useState("")
  const closeSettings = useCallback(() => setSettingsOpen(false), [])
  const closeHelp = useCallback(() => setHelpOpen(false), [])
  const closePractice = useCallback(() => setPracticeOpen(false), [])
  const canSend = shell || (listener && !listenerOffline && maySend)
  const closeSend = useCallback(() => setSendOpen(false), [])
  const closeRecent = useCallback(() => setRecentOpen(false), [])
  const recentSeconds = useCallback(() => (listenerRef.current ? listenerHealthRef.current?.recent?.seconds : recentRef.current?.seconds) ?? 0, [])
  const recentClips = useCallback((seconds: number) => (listenerRef.current ? fetchListenerClips(seconds, apiToken()) : recentRef.current?.clips(seconds) ?? []), [])
  const changeKeep = (minutes: number) => {
    setKeepMinutes(minutes)
    recentRef.current?.keep(minutes)
    try {
      localStorage.setItem(RECENT_KEY, String(minutes))
    } catch {
      // Storage refused: the choice still holds for this session.
    }
  }

  async function importBackup(file: File) {
    try {
      const settings = readBackup(await file.text())
      for (const [key, value] of Object.entries(settings)) localStorage.setItem(key, value)
      setBackupNote(`Imported ${Object.keys(settings).length} settings. Reloading…`)
      window.setTimeout(() => window.location.reload(), 600)
    } catch (err) {
      setBackupNote(err instanceof Error ? err.message : "Could not read that file.")
    }
  }

  function resetSettings() {
    if (!window.confirm("Reset every FathomCW setting on this computer to its default? Your radio link and call stay.")) return
    for (const key of Object.keys(localStorage)) if (key.startsWith("fathom.") && key !== "fathom.apiToken") localStorage.removeItem(key)
    window.location.reload()
  }

  const settingsTabs = [
    { id: "station", label: "Station" },
    { id: "radio", label: "Radio" },
    { id: "decoder", label: "Decoder" },
    { id: "spots", label: "Spots & alerts" },
    { id: "contest", label: "Contest" },
    { id: "waterfall", label: "Waterfall" },
    { id: "bookmarks", label: "Bookmarks" },
    { id: "display", label: "Display" },
    { id: "backup", label: "Backup" },
    { id: "diagnostics", label: "Diagnostics" },
  ]

  return (
    <div
      className={`flex flex-col bg-abyss text-ink lg:h-full ${space.on ? "h-screen" : "min-h-screen"}`}
      onDragOver={(event) => event.preventDefault()}
      onDrop={(event) => {
        event.preventDefault()
        const file = event.dataTransfer.files[0]
        if (file) void takeFile(file)
      }}
    >
      <header className="flex flex-wrap items-center gap-x-4 gap-y-2 border-b border-line bg-panel px-4 py-2">
        <h1 className="m-0 flex items-center gap-2 text-base font-semibold" title="FathomCW · Morse decoder">
          <img src="/favicon.svg" width="24" height="24" alt="" />
          FathomCW
        </h1>
        <div
          className="flex max-w-full flex-wrap items-center gap-x-2 gap-y-1 rounded-md border border-line bg-panel px-2 py-1"
          aria-label="Frequency"
          title={rig?.error || rig?.link || "No radio connected. Enter the dial frequency or open Settings → Radio."}
        >
          <button
            type="button"
            className={`inline-flex min-h-8 items-center gap-1 whitespace-nowrap rounded px-1.5 font-mono text-[11px] hover:bg-white/5 ${
              rig?.state === "connected" ? "text-foam" : rig?.state === "reconnecting" ? "text-amber" : "text-muted"
            }`}
            aria-label={`Radio: ${rigLabel(rig)}. Open radio settings`}
            title={`${rigLabel(rig)}. Open radio settings`}
            onClick={() => {
              setSettingsTab("radio")
              setSettingsOpen(true)
            }}
          >
            <span aria-hidden="true" className={`h-2.5 w-2.5 rounded-full ${rig?.state === "connected" ? "bg-foam" : rig?.state === "reconnecting" ? "bg-amber" : "bg-muted"}`} />
            CAT {rig?.state === "connected" ? "✓" : rig?.state === "unknown" ? "?" : "✗"}
          </button>
          {catConnected && (rig?.modeNote ?? rigModeNote(rig?.mode)) ? (
            <span className="text-[11px] text-amber" title={rig?.modeNote ?? rigModeNote(rig?.mode) ?? ""}>
              {rig?.mode} as USB
            </span>
          ) : null}
          {dialDraft === null ? (
            <span
              className="flex h-8 min-w-32 items-center justify-end"
              title="Turn the wheel over a digit, click its top or bottom half, or use the arrow keys, to tune by that digit. Double-click to type a frequency."
            >
              <DigitDial
                hz={dialKhz * 1000}
                onChange={(hz) => void dialFromDigits(hz / 1000)}
                onEdit={(hz) => !catConnected && setDialDraft(String(Number((hz / 1000).toFixed(3))))}
                onUnchanged={(hz) => setStatus(`The dial stays at ${dialKhz.toFixed(3)} kHz: nothing tuned to ${(hz / 1000).toFixed(3)} kHz. Connect a radio in Settings → Radio to tune from here.`)}
              />
            </span>
          ) : (
            <input
              autoFocus
              className="h-8 w-32 bg-transparent text-right font-mono text-xl font-semibold text-ink outline-none"
              inputMode="decimal"
              aria-label="Dial kHz"
              title="Dial frequency in kHz"
              value={dialDraft}
              onChange={(event) => {
                setDialDraft(event.target.value)
                const khz = parseDialKhz(event.target.value)
                if (khz !== null) setDialKhz(khz)
              }}
              onBlur={() => setDialDraft(null)}
              onKeyDown={(event) => {
                if (event.key === "Enter" || event.key === "Escape") event.currentTarget.blur()
              }}
            />
          )}
          <span className="text-xs text-muted" title="The dial reads MHz . kHz . Hz">MHz</span>
          <span className="whitespace-nowrap font-mono text-xs text-muted">
            {catConnected ? rig?.mode : "no radio"}
            {currentBand ? ` · ${currentBand} m` : ""}
          </span>
          <label
            className="ml-1 flex items-center gap-1 text-[11px] text-muted"
            title="Type your radio's RIT (clarifier) offset when it is on, so the waterfall scale matches what you hear. FathomCW does not set RIT on the radio, and spot frequencies and clicks always use the station's own frequency. -9999 to 9999 Hz."
          >
            RIT
            <input
              className="h-7 w-14 rounded border border-line bg-abyss px-1 text-right font-mono text-xs text-ink"
              inputMode="numeric"
              aria-label="RIT Hz"
              value={ritDraft ?? String(ritHz)}
              onChange={(event) => setRitDraft(event.target.value)}
              onBlur={() => {
                if (ritDraft !== null) setRitHz(clampRit(ritDraft, ritHz))
                setRitDraft(null)
              }}
              onKeyDown={(event) => {
                if (event.key === "Enter") event.currentTarget.blur()
                if (event.key === "Escape") {
                  setRitDraft(null)
                  event.currentTarget.blur()
                }
              }}
            />
          </label>
        </div>
        <nav className="flex max-w-full flex-nowrap gap-0.5 overflow-x-auto sm:flex-wrap" aria-label="Bands">
          {bandButtons.map((band) => (
            <button
              key={band.name}
              type="button"
              className={`h-7 min-w-8 rounded px-1.5 font-mono text-xs ${
                currentBand === band.name ? "bg-amber text-abyss" : "text-muted hover:bg-white/5 hover:text-ink"
              }`}
              title={`${band.name} m: ${bandTarget(band.name, prefs.bandMemory)?.toFixed(1)} kHz${catConnected ? "" : " (sets the dial label; no radio)"}`}
              onClick={() => void goBand(band.name)}
            >
              {band.name}
            </button>
          ))}
        </nav>
        {beacon || beaconHere ? (
          <div className="flex items-center gap-2 text-xs" role="group" aria-label="Beacon">
            {beaconHere ? <span title="By the computer's clock. A beacon may be off the air.">Turn of <span className="font-mono">{beaconHere}</span>, {BEACONS[beaconHere]}</span> : null}
            {beacon ? (
              <Button size="sm" onClick={() => followBeacon("")}>
                Stop following {beacon}
              </Button>
            ) : null}
          </div>
        ) : null}
        <div className="ml-auto flex max-w-full flex-wrap items-center gap-x-3 gap-y-2">
          <div className="flex rounded-md border border-line p-0.5">
            <ModeButton
              active={mode === "offline"}
              onClick={() => {
                if (listener && followServer.current) {
                  // Leave the listener running, but stop drawing it so a recording can be opened here.
                  followServer.current = false
                  if (!player) setAnalysis(null)
                  setStatus("Recording mode. The listener keeps running; press Live to watch it again.")
                }
                setMode("offline")
              }}
            >
              Recording
            </ModeButton>
            <ModeButton
              active={mode === "live"}
              onClick={() => {
                followServer.current = true
                setMode("live")
              }}
            >
              Live
            </ModeButton>
          </div>
          <UtcClock seconds={prefs.utcSeconds} />
          <button
            type="button"
            className="inline-flex min-h-8 items-center gap-1 rounded-md px-2 text-xs text-muted hover:bg-white/5 hover:text-ink"
            aria-label="Practice"
            title="Learn and practice Morse"
            onClick={() => {
              // Practice never runs beside a keyer that could transmit.
              setSendOpen(false)
              setPracticeOpen(true)
            }}
          >
            <GraduationCap size={16} aria-hidden="true" />
            <span className="hidden sm:inline">Practice</span>
          </button>
          <button
            type="button"
            className="inline-flex min-h-8 items-center gap-1 rounded-md px-2 text-xs text-muted hover:bg-white/5 hover:text-ink"
            aria-label="Help"
            title="Quick start and keyboard shortcuts (?)"
            onClick={() => setHelpOpen(true)}
          >
            <CircleHelp size={16} aria-hidden="true" />
            <span className="hidden sm:inline">Help</span>
          </button>
          {canSend ? (
            <Button variant={sendOpen ? "default" : "outline"} size="sm" aria-pressed={sendOpen} title="Send CW through the station" onClick={() => setSendOpen((open) => !open)}>
              Send CW
            </Button>
          ) : null}
          {newer ? (
            <Button
              variant="ghost"
              size="sm"
              onClick={() => {
                setNewer(null)
                setSettingsTab("diagnostics")
                setSettingsOpen(true)
              }}
            >
              Version {newer} available
            </Button>
          ) : null}
          <Button variant={settingsOpen ? "default" : "outline"} size="sm" aria-label="Settings" title="Settings (S)" onClick={() => setSettingsOpen((open) => !open)}>
            <SettingsIcon size={15} />
            <span className="hidden sm:inline">Settings</span>
          </Button>
        </div>
        {busy ? (
          <div className="h-1 basis-full overflow-hidden rounded-full bg-line">
            <div className="h-full bg-amber transition-[width] duration-300" style={{ width: `${Math.round(progress * 100)}%` }} />
          </div>
        ) : null}
      </header>

      {sendOpen && canSend ? <SendPanel onPage={!shell} split={focusSplit} call={focus?.call ?? ""} myCall={spotterCall} rigMode={rig?.mode ?? null} onClose={closeSend} /> : null}

      <section className="flex flex-wrap items-center gap-x-3 gap-y-2 border-b border-line bg-panel/60 px-4 py-2 text-sm" aria-label="Toolbar">
        {mode === "offline" ? (
          <>
            <Button size="sm" disabled={busy} onClick={() => fileRef.current?.click()}>
              <Upload size={15} />
              Open a recording
            </Button>
            {fileName && !isRawName(fileName) ? null : (
            <label className="flex items-center gap-2 text-xs text-muted" title="Only raw files (s16, f32, cf32, cs16, cu8) need this. WAV and MP3 carry their own rate.">
              Sample rate (raw files only)
              <input
                className="h-8 w-24 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
                inputMode="numeric"
                aria-label="Sample rate for raw files (Hz)"
                value={rawRate}
                onChange={(event) => setRawRate(Number(event.target.value) || 0)}
              />
            </label>
            )}
            <span className="truncate text-xs text-muted">{fileName || "WAV, MP3, FLAC, Ogg, AAC, I/Q WAV, raw s16/f32/cf32/cs16/cu8"}</span>
            <input
              ref={fileRef}
              className="hidden"
              type="file"
              accept="audio/*,.wav,.mp3,.flac,.ogg,.opus,.m4a,.aac,.pcm,.s16,.f32,.cf32,.cs16,.cu8,.iq"
              onChange={(event) => {
                const file = event.target.files?.[0]
                if (file) void takeFile(file)
              }}
            />
          </>
        ) : (
          <>
            {listener ? null : (
              <Button size="sm" variant={live || inputLost ? "default" : "outline"} onClick={() => void toggleMic()}>
                <Radio size={15} />
                {live || inputLost ? "Stop" : "Start"}
              </Button>
            )}
            {listener && listenerHealth?.recent ? (
              <Button size="sm" variant="outline" title="Decode the listener's last minutes again while it carries on" onClick={() => setRecentOpen(true)}>
                Copy again
              </Button>
            ) : null}
            {listener && serverSource !== "audio input" ? (
              // Only a sound-card listener can switch inputs from here.
              <span className="flex items-center gap-2 text-xs text-muted" data-testid="listener-source">
                {inputLabel}
                <span className="font-mono text-ink" title="Set where the listener runs, with its command-line options.">
                  {serverSource ? describeSource(serverSource) : "unknown"}
                </span>
              </span>
            ) : (
            <label className="flex items-center gap-2 text-xs text-muted">
              {inputLabel}
              <select
                className="h-8 max-w-[16rem] rounded-md border border-line bg-abyss px-2 text-sm text-ink"
                aria-label="Input"
                value={listener ? serverDevice : browserDevice}
                onChange={(event) => {
                  const value = event.target.value
                  if (listener) void pickServerInput(value)
                  else void pickBrowserInput(value)
                }}
              >
                {listener || !nativeInputs.length ? <option value="">Default input</option> : null}
                {listener
                  ? (serverDevice && !serverInputs.includes(serverDevice) ? [serverDevice, ...serverInputs] : serverInputs).map((name) => (
                      <option key={name} value={name}>
                        {name}
                      </option>
                    ))
                  : [
                      ...(browserDevice && !browserInputs.some((device) => device.id === browserDevice)
                        ? [{ id: browserDevice, label: inputLost || "Saved input" }]
                        : []),
                      ...browserInputs,
                    ].map((device) => (
                      <option key={device.id} value={device.id}>
                        {device.label}
                      </option>
                    ))}
              </select>
            </label>
            )}
            {listener ? null : (
              <>
                <label
                  className="flex items-center gap-2 text-xs text-muted"
                  title="I/Q is the stereo output of an SDR or a radio's I/Q port: left I, right Q. The dial is the centre of the band you see."
                >
                  Format
                  <select
                    className="h-8 rounded-md border border-line bg-abyss px-2 text-sm text-ink"
                    aria-label="Input format"
                    value={inputFormat.iq ? "iq" : "audio"}
                    onChange={(event) => void changeInputFormat({ ...inputFormat, iq: event.target.value === "iq" })}
                  >
                    <option value="audio">Receiver audio</option>
                    <option value="iq">I/Q (stereo)</option>
                  </select>
                </label>
                {isNativeInput(browserDevice)
                  ? (() => {
                      const card = nativeInputs.find((input) => input.deviceId === browserDevice)
                      const rates = nativeRatesFor(card)
                      return (
                        <label
                          className="flex items-center gap-2 text-xs text-muted"
                          title="The card runs at exactly this rate. With I/Q, that is how many hertz of band you see. Only the rates the card (or the system's sound settings) allow are listed."
                        >
                          Rate
                          <select
                            className="h-8 rounded-md border border-line bg-abyss px-2 text-sm text-ink"
                            aria-label="Sample rate"
                            value={nativeRateFor(card, nativeRate)}
                            onChange={(event) => void changeNativeRate(Number(event.target.value))}
                          >
                            {rates.map((rate) => (
                              <option key={rate} value={rate}>
                                {rate / 1000} kHz
                              </option>
                            ))}
                          </select>
                        </label>
                      )
                    })()
                  : null}
                {inputFormat.iq ? (
                  <label className="flex items-center gap-2 text-xs text-muted" title="Tick this if the band looks mirrored: stations below the centre show above it.">
                    <input
                      type="checkbox"
                      checked={inputFormat.swap}
                      onChange={(event) => void changeInputFormat({ ...inputFormat, swap: event.target.checked })}
                    />
                    Swap I/Q
                  </label>
                ) : null}
                <Button
                  size="sm"
                  variant={recording ? "default" : "outline"}
                  disabled={!live}
                  aria-pressed={recording}
                  title={live ? "Record the input to a WAV you can open in Recording mode (R)" : "Start the input to record"}
                  onClick={() => (recording ? finishRecording() : startRecording())}
                >
                  {recording ? `● Stop and save ${formatClock(recordSeconds ?? 0)}` : "Record"}
                </Button>
                <Button size="sm" variant="outline" disabled={!live || hideCopy} title={hideCopy ? "Off in an unassisted entry" : live ? "Decode the last minutes again while Live carries on" : "Start the input first"} onClick={() => setRecentOpen(true)}>
                  Copy again
                </Button>
                {shell && !recording ? (
                  <Button size="sm" variant="outline" title="What the Fathom apps recorded on this computer" onClick={() => setListOpen(true)}>
                    Recordings
                  </Button>
                ) : null}
                {hasLastRecording && !recording ? (
                  <Button size="sm" variant="outline" title="Open the last recording in Recording mode and copy it again" onClick={playLast}>
                    Play last
                  </Button>
                ) : null}
              </>
            )}
          </>
        )}
        <div className="ml-auto flex flex-wrap items-center gap-2 text-xs text-muted">
          {bandList.length ? (
            <label className="flex items-center gap-1.5" title="The band the listener draws, on every page that shows it. All bands are copied all the time.">
              Show
              <select
                className="h-8 rounded-md border border-line bg-abyss px-2 text-ink"
                data-testid="shown-band"
                value={bandList.find((band) => band.shown)?.index ?? 0}
                onChange={(event) => showBand(Number(event.target.value))}
              >
                {bandList.map((band) => (
                  <option key={band.index} value={band.index}>
                    {band.label}
                  </option>
                ))}
              </select>
            </label>
          ) : null}
          {bandList.length > 1 ? (
            <label className="flex min-h-8 items-center gap-1.5" title="A small live waterfall for each of the other bands, under the large one">
              <input type="checkbox" checked={prefs.otherBands} onChange={(event) => setPref("otherBands", event.target.checked)} />
              Other bands
            </label>
          ) : null}
          <label className="flex items-center gap-1.5" title="Width of the band on screen. The mouse wheel over the waterfall zooms around the pointer; Shift+wheel pans. Zoom stops at 64 FFT bins across; a larger FFT size (Settings → Display FFT) zooms deeper.">
            Zoom
            <input
              type="range"
              className="w-28"
              min="0"
              max={Math.log2(maxZoom)}
              step="0.05"
              aria-label="Zoom"
              value={Math.log2(Math.min(waterfall.zoom, maxZoom))}
              onChange={(event) => {
                const zoom = Math.pow(2, Number(event.target.value))
                setWaterfall((view) => ({ ...view, zoom: zoom < 1.03 ? 1 : zoom, centerHz: zoom < 1.03 ? null : view.centerHz }))
              }}
            />
            <span className="w-16 font-mono text-ink" data-testid="span">
              {shownSpanHz === null ? "" : shownSpanHz >= 1000 ? `${(shownSpanHz / 1000).toFixed(shownSpanHz >= 10000 ? 0 : 1)} kHz` : `${Math.round(shownSpanHz)} Hz`}
            </span>
          </label>
          <label className="flex min-h-8 items-center gap-1.5" title="Show only the part of the spectrum your receiver's filter fills (F)">
            <input
              type="checkbox"
              checked={waterfall.fit}
              onChange={(event) => setWaterfall((view) => ({ ...view, fit: event.target.checked, centerHz: null }))}
            />
            Fit to filter
          </label>
          <Button
            size="sm"
            variant={waterfall.paused ? "default" : "outline"}
            title="Space"
            onClick={() => setWaterfall((view) => ({ ...view, paused: !view.paused }))}
          >
            {waterfall.paused ? "Resume waterfall" : "Pause waterfall"}
          </Button>
        </div>
        <div className="basis-full truncate text-xs text-muted" role="status" aria-live="polite" data-testid="status">
          {statusLine(status, statusFresh, receiverSummary(mode === "offline", recordingSummary, summary, liveNoAudio))}
        </div>
      </section>

      {listener && serverSource === "rtl_tcp" && mode === "live" ? (
        <section className="flex flex-wrap items-center gap-3 border-b border-line px-4 py-2 text-xs text-muted" aria-label="RTL-SDR tuner">
          <span className="tracking-[0.12em]">LISTENER</span>
          <label className="flex items-center gap-2">
            RTL gain dB
            <input
              className="h-8 w-16 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
              placeholder="auto"
              onBlur={(event) => {
                const text = event.target.value.trim()
                if (!text) void postListener({ gainAuto: true })
                else void postListener({ gainDb: Number(text) })
              }}
            />
          </label>
          <label className="flex items-center gap-2">
            AGC
            <input type="checkbox" defaultChecked onChange={(event) => void postListener({ agc: event.target.checked })} />
          </label>
          <label className="flex items-center gap-2">
            Direct
            <select
              className="h-8 rounded-md border border-line bg-abyss px-2 text-ink"
              defaultValue="2"
              onChange={(event) => void postListener({ directSampling: Number(event.target.value) })}
            >
              <option value="0">Off</option>
              <option value="1">I</option>
              <option value="2">Q</option>
            </select>
          </label>
          <label className="flex items-center gap-2">
            ppm
            <input
              className="h-8 w-16 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
              defaultValue="0"
              onBlur={(event) => void postListener({ ppm: Number(event.target.value) || 0 })}
            />
          </label>
          <label className="flex items-center gap-2">
            Center Hz
            <input
              className="h-8 w-28 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
              defaultValue="14025000"
              onBlur={(event) => void postListener({ centerHz: Number(event.target.value) || 0 })}
            />
          </label>
        </section>
      ) : null}
      {hideCopy && contestView ? (
        <div className="flex items-center gap-3 border-b border-line px-4 py-2 text-sm" role="status" data-testid="unassisted">
          {unassistedWords(contestView)}
          {contestView.silent ? (
            <Button size="sm" variant="outline" title="Show decoded calls and spots" onClick={() => {
              if (!window.confirm("Show decoded calls and spots? This changes your contest entry to assisted.")) return
              void showAgain().then(readContest).then(setContestView, (err) => setError(String(err)))
            }}>
              Switch to assisted…
            </Button>
          ) : null}
        </div>
      ) : null}
      {listener && listenerOffline ? (
        <div className="border-b border-amber/40 bg-amber/10 px-4 py-2 text-sm text-amber" role="alert" data-testid="listener-offline">
          Listener offline, retrying. The waterfall and spots are frozen and the radio state is unknown until it answers again.
        </div>
      ) : null}
      {listener && (serverStalled || listenerInputProblem) && !live && !listenerOffline ? (
        <div className="border-b border-amber/40 bg-amber/10 px-4 py-2 text-sm text-amber" role="alert" data-testid="input-stopped">
          {inputStoppedBanner(listenerHealth, serverSource)}
        </div>
      ) : null}
      {overloaded ? (
        <div className="border-b border-amber/40 bg-amber/10 px-4 py-2 text-sm text-amber" role="status" data-testid="receiver-overloaded">
          {overloaded}
        </div>
      ) : null}
      {inputLost ? (
        <div className="border-b border-amber/40 bg-amber/10 px-4 py-2 text-sm text-amber">
          Input lost ({inputLost}). FathomCW will listen again when that device comes back.
        </div>
      ) : null}
      {error ? (
        <div className="flex items-start gap-3 border-b border-red-900 bg-red-950/50 px-4 py-2 text-sm text-red-200" role="alert">
          <span className="flex-1">{error}</span>
          <button type="button" className="text-red-200/80 hover:text-red-100" aria-label="Dismiss" onClick={() => setError("")}>
            ×
          </button>
        </div>
      ) : null}
      {alerts.length ? (
        <div className="flex flex-wrap gap-2 border-b border-pink-500/40 bg-pink-500/10 px-4 py-2 text-sm" role="status" aria-label="Watch list alerts">
          {alerts.map((alert) => (
            <span key={alert.id} className="flex items-center gap-2 rounded border border-pink-400/50 px-2 py-0.5 font-mono text-ink">
              <button
                type="button"
                className="hover:underline"
                title="Tune to it"
                onClick={() => {
                  const spot = spotRows.find((row) => row.callsign === alert.call)
                  if (spot) void clickSpot(spot)
                }}
              >
                ★ {alert.call} {alert.khz.toFixed(1)}
              </button>
              <button type="button" aria-label="Dismiss alert" onClick={() => setAlerts((old) => old.filter((a) => a.id !== alert.id))}>
                ×
              </button>
            </span>
          ))}
        </div>
      ) : null}

      {space.on ? (
        <main className="flex min-h-0 flex-1 flex-col">
          <WorkspaceView set={PANELS} all={space} onChange={setSpace} draw={(id) => ({ waterfall: waterfallPart, tuned: tunedPart, spots: spotsPart, copy: copyPart })[id]} empty="Every panel is hidden. Settings, Display shows them." />
        </main>
      ) : (
      <main className="grid flex-1 grid-cols-1 lg:min-h-0 lg:[grid-template-columns:var(--cols)]" style={{ ["--cols" as string]: gridColumns }}>
        {prefs.spotsSide === "left" ? (
          <>
            {spotsPane}
            {waterfallPane}
          </>
        ) : (
          <>
            {waterfallPane}
            {spotsPane}
          </>
        )}
      </main>
      )}

      <Drawer open={listOpen} title="Recordings" onClose={() => setListOpen(false)}>
        {listOpen ? <RecordingList read={readRecordings} forget={forgetRecording} open={{ name: "Copy it", can: canCopy, go: openListed }} /> : null}
      </Drawer>

      <Drawer open={settingsOpen} title="Settings" tabs={settingsTabs} tab={settingsTab} onTab={setSettingsTab} onClose={closeSettings}>
        {settingsTab === "station" ? (
          <>
            {shell ? (
              <StationOffer
                className="mb-3"
                ask={stationIdentity}
                // The grid stays while spots are uploaded with it.
                own={{ call: spotFeed?.call ?? "", ...(pskSettings.enabled ? {} : { grid: pskSettings.grid }) }}
                onUse={({ call, grid }) => {
                  if (call !== undefined) void applySpotCall(call)
                  if (grid !== undefined) setPskSettings((old) => (old.enabled ? old : { ...old, grid }))
                }}
              />
            ) : null}
            <Group title="Spot port for loggers (telnet)">
              {shell ? (
                <div role="group" aria-label="Logger spot feed">
                  <Field label="Your call" hint="Sent as the spotter on the telnet port (CALL-#). Saved on this computer.">
                    <input
                      className={`${inputClass} w-28 font-mono uppercase`}
                      aria-label="Spotter callsign"
                      placeholder="N0CALL"
                      value={spotCall}
                      onChange={(event) => setSpotCall(event.target.value.toUpperCase())}
                      onKeyDown={(event) => {
                        if (event.key === "Enter") void applySpotCall()
                      }}
                    />
                    <Button size="sm" variant="outline" onClick={() => void applySpotCall()} disabled={spotCall === (spotFeed?.call ?? "")}>
                      Save
                    </Button>
                  </Field>
                  <Field label="Status">
                    <span className={spotFeed?.error || spotCallError ? "text-red-300" : "text-ink"} data-testid="spot-feed">
                      {spotCallError || (spotFeed ? describeFeed(spotFeed) : "Spot port starting…")}
                    </span>
                  </Field>
                  <Field
                    label="Port address"
                    hint={
                      spotFeed?.addressLocked
                        ? "Set by FATHOM_TELNET when the app started."
                        : "127.0.0.1:7300 is this computer only. 0.0.0.0:7300 lets loggers on other computers connect."
                    }
                  >
                    <input
                      className={`${inputClass} w-40 font-mono`}
                      aria-label="Telnet address"
                      placeholder="127.0.0.1:7300"
                      value={portAddress}
                      disabled={spotFeed?.addressLocked}
                      onChange={(event) => setPortAddress(event.target.value.trim())}
                      onKeyDown={(event) => {
                        if (event.key === "Enter") void applySpotPort(portPassword || undefined)
                      }}
                    />
                  </Field>
                  <Field label="Password" hint={spotFeed?.passwordSet ? "A password is set. Type a new one to change it." : "None. Loggers log in with just a call."}>
                    <input
                      className={`${inputClass} w-40 font-mono`}
                      type="password"
                      aria-label="Telnet password"
                      placeholder={spotFeed?.passwordSet ? "••••••" : "none"}
                      value={portPassword}
                      onChange={(event) => setPortPassword(event.target.value)}
                      onKeyDown={(event) => {
                        if (event.key === "Enter") void applySpotPort(portPassword || undefined)
                      }}
                    />
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => void applySpotPort(portPassword || undefined)}
                      disabled={portPassword === "" && portAddress === (spotFeed?.address ?? "")}
                    >
                      Apply
                    </Button>
                    {spotFeed?.passwordSet ? (
                      <Button size="sm" variant="outline" onClick={() => void applySpotPort("")}>
                        Remove
                      </Button>
                    ) : null}
                  </Field>
                  {portError ? (
                    <p className="text-xs text-red-300" role="alert">
                      {portError}
                    </p>
                  ) : null}
                  {isOpenAddress(spotFeed?.address ?? "") && !spotFeed?.passwordSet ? (
                    <p className="text-xs text-amber" role="status">
                      Other computers can reach this port with no password. Set one if the network is not yours alone.
                    </p>
                  ) : null}
                  <p className="mt-1 text-xs text-muted">
                    In your logger, add <span className="font-mono text-ink">{spotFeed?.address ?? "127.0.0.1:7300"}</span> as a telnet cluster node. Each logger can ask for CQ spots only with SET/FILTER CQ.
                  </p>
                </div>
              ) : listener ? (
                <div role="group" aria-label="Logger feed">
                  <Field label="Your call">
                    <span className="font-mono text-ink" data-testid="listener-call">
                      {serverCall || "not set"}
                    </span>
                  </Field>
                  <Field label="Telnet port">
                    <span className="font-mono text-ink" data-testid="listener-telnet">
                      {listenerTelnet
                        ? `${listenerTelnet.address} · ${listenerTelnet.passwordSet ? "password set" : "no password"} · ${listenerTelnet.clients} logger${listenerTelnet.clients === 1 ? "" : "s"}${listenerTelnet.stopped ? " · held by the logger (SKIMMER/STOP)" : ""}`
                        : "…"}
                    </span>
                  </Field>
                  <p className="mt-1 text-xs text-muted">
                    The listener spots under this call and serves the telnet port for loggers. Change them with its --call, --telnet and --telnet-password options (or call =, telnet =, telnet_password = in its config file) and restart it.
                  </p>
                </div>
              ) : (
                <p className="text-xs text-muted">
                  The telnet spot port runs in the desktop app and on the Linux listener. This browser tab can still export CSV and ADIF from the spot list.
                </p>
              )}
            </Group>
            <Group title="PSK Reporter">
              {shell || listener ? (
                <div role="group" aria-label="PSK Reporter">
                  <p className="mb-2 text-xs text-muted">
                    Off unless you turn it on. When on, {listener ? "the listener" : "FathomCW"} sends pskreporter.info your call, grid and antenna, and every
                    confirmed station it copies (call, frequency, SNR, time), at most every five minutes. Busted calls are never sent.
                  </p>
                  <Field label="Grid square" hint="Your Maidenhead locator, 4 or 6 characters.">
                    <input
                      className={`${inputClass} w-24 font-mono`}
                      aria-label="PSK Reporter grid"
                      placeholder="FN31pr"
                      value={pskSettings.grid}
                      disabled={pskSettings.enabled}
                      aria-invalid={pskSettings.grid && !normalizeGrid(pskSettings.grid) ? true : undefined}
                      onChange={(event) => setPskSettings((old) => ({ ...old, grid: event.target.value.trim().slice(0, 6) }))}
                    />
                    {pskSettings.grid.length >= 4 && !normalizeGrid(pskSettings.grid) ? (
                      <span className="basis-full text-[11px] text-amber" role="alert">
                        Not a Maidenhead locator: two letters A-R, two digits, then optionally two letters a-x (FN31 or FN31pr).
                      </span>
                    ) : null}
                  </Field>
                  <Field label="Antenna" hint="Optional. Shown on the PSK Reporter map.">
                    <input
                      className={`${inputClass} w-48`}
                      aria-label="PSK Reporter antenna"
                      placeholder="Inverted V at 12 m"
                      value={pskSettings.antenna}
                      disabled={pskSettings.enabled}
                      onChange={(event) => setPskSettings((old) => ({ ...old, antenna: event.target.value.slice(0, 64) }))}
                    />
                  </Field>
                  <label className="flex w-fit items-center gap-2 text-sm">
                    <input
                      type="checkbox"
                      aria-label="Report spots to PSK Reporter"
                      checked={pskSettings.enabled}
                      onChange={(event) => void setPskOn(event.target.checked)}
                    />
                    Report my confirmed spots to PSK Reporter
                  </label>
                  <p className={`mt-2 text-xs ${pskError || pskStatus?.error ? "text-red-300" : "text-ink"}`} data-testid="psk-status">
                    {pskError || pausedPsk(offline, pskSettings.enabled) || describePsk(pskStatus)}
                  </p>
                </div>
              ) : (
                <p className="text-xs text-muted">
                  PSK Reporter uploads run in the desktop app and on the Linux listener, and are off until you turn them on.
                </p>
              )}
            </Group>
            <Group title="Watch list">
              <textarea
                className="h-28 w-full rounded-md border border-line bg-panel p-2 font-mono text-sm text-ink"
                aria-label="Watch list"
                placeholder={"VP8*  3Y0X  */MM\nW1AMXY   # club station"}
                value={prefs.watchList}
                onChange={(event) => setPref("watchList", event.target.value)}
              />
              <p className="mt-1 text-xs text-muted">
                Calls to flag with ★, one or more per line. * matches any run, ? one character, # starts a note. {watchRules.length} pattern
                {watchRules.length === 1 ? "" : "s"}.
              </p>
              <Field label="Beep">
                <input type="checkbox" aria-label="Beep on a watched call" checked={prefs.alertSound} onChange={(event) => setPref("alertSound", event.target.checked)} />
                <Button size="sm" variant="ghost" onClick={() => beep()}>
                  Test
                </Button>
              </Field>
              <Field label="Desktop notification" hint="Shows even when FathomCW is behind your logger.">
                <input
                  type="checkbox"
                  aria-label="Desktop notification"
                  checked={prefs.alertNotify}
                  onChange={(event) => {
                    const on = event.target.checked
                    setPref("alertNotify", on)
                    if (on && typeof Notification !== "undefined" && Notification.permission === "default") void Notification.requestPermission()
                  }}
                />
              </Field>
            </Group>
          </>
        ) : null}
        {settingsTab === "radio" ? (
          <>
            <p className="mb-3 text-xs text-muted">
              {catConnected
                ? `Connected: ${rigLabel(rig)} · ${(dialKhz).toFixed(3)} kHz ${rig?.mode ?? ""}`
                : "With a radio connected the dial follows the VFO, clicks tune it, and band buttons change band."}
            </p>
            {catConnected && (rig?.modeNote ?? rigModeNote(rig?.mode)) ? (
              <p className="mb-3 text-xs text-amber" role="status">{rig?.modeNote ?? rigModeNote(rig?.mode)}</p>
            ) : null}
            <RadioSetup current={rig?.link} onChanged={() => void readRig().then((next) => next && setRig(next))} />
            <Group title="Frequency">
              <p className="text-xs text-muted">
                These change what the dial read over CAT means on the air, and are undone when FathomCW tunes the radio. A listener on a Pi reads its own radio and does not use them.
              </p>
              <Field label="Transverter offset kHz" hint="Added to the radio's dial. A 2 m transverter on a 28 MHz IF is 116000. 0 without one.">
                <NumberInput
                  className="w-28"
                  label="Transverter offset kHz"
                  integer={false}
                  min={-TRANSVERTER_MAX_KHZ}
                  max={TRANSVERTER_MAX_KHZ}
                  value={transverterKhz}
                  onCommit={setTransverterKhz}
                />
              </Field>
              <Field label="Calibration ppm" hint="Reference error of the radio (or transverter). +1 ppm moves 14 MHz up 14 Hz.">
                <input
                  key={`ppm-${ppm}`}
                  className={`${inputClass} w-20 font-mono`}
                  inputMode="decimal"
                  aria-label="Calibration ppm"
                  defaultValue={ppm}
                  onBlur={(event) => setPpm(Math.max(-200, Math.min(200, Number(event.target.value) || 0)))}
                  onKeyDown={(event) => event.key === "Enter" && event.currentTarget.blur()}
                />
              </Field>
              <Field label="Known frequency (kHz)" hint="Follow a signal whose frequency you know (a beacon, WWV, a net station), type where it really is, and press Calibrate.">
                <input
                  className={`${inputClass} w-28 font-mono`}
                  inputMode="decimal"
                  aria-label="Known frequency kHz"
                  placeholder="kHz"
                  value={calTrueKhz}
                  onChange={(event) => setCalTrueKhz(event.target.value)}
                />
                <Button
                  size="sm"
                  variant="outline"
                  disabled={!focus || !(Number(calTrueKhz) > 0)}
                  onClick={() => {
                    if (!focus) return
                    const next = ppmFrom(focus.rfHz, Number(calTrueKhz) * 1000, ppm)
                    if (Math.abs(next) > 200) {
                      setError(`That would be ${next.toFixed(1)} ppm. Check the frequency and that you are following the right signal.`)
                      return
                    }
                    setPpm(next)
                    setStatus(`Calibrated: ${(focus.rfHz / 1000).toFixed(3)} kHz now reads ${Number(calTrueKhz).toFixed(3)} kHz (${next.toFixed(2)} ppm).`)
                  }}
                >
                  Calibrate
                </Button>
                <span className="text-xs text-muted">{focus ? `Following ${focus.call || "a signal"} at ${(focus.rfHz / 1000).toFixed(3)} kHz` : "Follow a signal first"}</span>
              </Field>
              {!isIdentity(dialMap) ? (
                <Button size="sm" variant="outline" onClick={() => { setTransverterKhz(0); setPpm(0) }}>
                  Clear offset and calibration
                </Button>
              ) : null}
            </Group>
          </>
        ) : null}
        {settingsTab === "decoder" ? (
          <>
            <Group title="Receiver">
              <Field
                label="CW pitch (Hz)"
                hint={`Where your radio puts a zero-beat CW signal. Click-to-tune lands stations here.${
                  shell ? " With the radio's pitch ticked, FathomCW uses the pitch the radio reports over CAT (Hamlib radios that report it); typing a pitch unticks it." : ""
                }`}
              >
                <NumberInput
                  className="w-24"
                  label="Pitch"
                  min={PITCH_MIN_HZ}
                  max={PITCH_MAX_HZ}
                  value={pitchHz}
                  onCommit={(hz) => {
                    setPitchFromRadio(false)
                    setPitchHz(hz)
                  }}
                />
                {shell ? (
                  <label className="flex items-center gap-1 text-xs text-muted">
                    <input type="checkbox" aria-label="Use the radio's pitch" checked={pitchFromRadio} onChange={(event) => setPitchFromRadio(event.target.checked)} />
                    Use the radio's pitch{radioPitchHz !== null ? ` (${radioPitchHz} Hz)` : catConnected ? " (not reported)" : ""}
                  </label>
                ) : null}
              </Field>
              <Field label="Sideband" hint="Auto follows the radio's mode over CAT (USB-D and LSB-D count as USB and LSB). With no radio it is CW.">
                <select className={sel} aria-label="Sideband" value={sideband} onChange={(event) => setSideband(event.target.value)}>
                  <option value="auto">Auto</option>
                  <option value="cw">CW</option>
                  <option value="cw-r">CW-R</option>
                  <option value="usb">USB</option>
                  <option value="lsb">LSB</option>
                </select>
              </Field>
              <Field label="Dial shows" hint="Auto uses a carrier dial for CW and CW-R, and a suppressed-carrier dial for USB and LSB.">
                <select className={sel} aria-label="Dial reads" value={dialReference} onChange={(event) => setDialReference(event.target.value)}>
                  <option value="auto">Auto</option>
                  <option value="carrier">Carrier (CW)</option>
                  <option value="suppressed">Suppressed carrier (SSB)</option>
                </select>
              </Field>
            </Group>
            <Group title="Copy">
              <Field label="Sensitivity" hint="Higher hears weaker carriers, and more noise.">
                <input
                  type="range"
                  min="0.4"
                  max="3"
                  step="0.1"
                  aria-label="Sensitivity"
                  value={sensitivity}
                  onChange={(event) => {
                    const value = Number(event.target.value)
                    setSensitivity(value)
                    if (listener) void postListener({ sensitivity: value })
                  }}
                />
                <span className="font-mono text-xs">{sensitivity.toFixed(1)}</span>
              </Field>
              {listener ? null : (
                <Field
                  label="Live squelch dB"
                  hint="Live copy and waterfall labels show a station only once its SNR reaches this, so an empty band prints nothing. Noise reads 0 to 2 dB; readable CW reads 4 dB and up. 0 shows everything the decoder follows."
                >
                  <input
                    className={`${inputClass} w-16 font-mono`}
                    inputMode="numeric"
                    aria-label="Live squelch"
                    value={prefs.liveSquelchDb}
                    onChange={(event) => setPref("liveSquelchDb", Math.max(0, Math.min(30, Number(event.target.value) || 0)))}
                  />
                </Field>
              )}
              <Field label="Noise blanker" hint="Silences static crashes and pops before decoding. Leave it off on a quiet band; try Low or Medium in summer QRN. High can nick the start of very loud, hard-keyed signals.">
                <select
                  className={sel}
                  aria-label="Noise blanker"
                  value={noiseBlanker}
                  onChange={(event) => {
                    const value = event.target.value as NoiseBlanker
                    setNoiseBlanker(value)
                    if (listener) void postListener({ noiseBlanker: value })
                  }}
                >
                  {NOISE_BLANKERS.map((level) => (
                    <option key={level} value={level}>
                      {level[0].toUpperCase() + level.slice(1)}
                    </option>
                  ))}
                </select>
              </Field>
              <Field label="I/Q balance" hint="I/Q input and I/Q recordings only. Measures the gain and phase mismatch between I and Q and corrects it, so a strong station leaves less of a mirror image on the other side of the centre. Diagnostics shows the measured image rejection.">
                <label className="flex items-center gap-2 text-xs text-muted">
                  <input
                    type="checkbox"
                    aria-label="I/Q balance"
                    checked={iqBalance}
                    onChange={(event) => {
                      const on = event.target.checked
                      setIqBalance(on)
                      if (listener) void postListener({ iqBalance: on })
                    }}
                  />
                  Reduce mirror images
                </label>
              </Field>
              <Field
                label="Decode audio from / to (Hz, 0 = all)"
                hint={
                  listener
                    ? "The listener decodes its whole input. This range applies to audio decoded on this computer."
                    : "Only decode carriers in this range (distance from centre for I/Q). 0 – 0 decodes everything."
                }
              >
                <NumberInput label="Decode band lower limit (Hz)" min={0} max={DECODE_BAND_MAX_HZ} disabled={listener} value={bandLowHz} onCommit={setBandLowHz} />
                –
                <NumberInput label="Decode band upper limit (Hz)" min={0} max={DECODE_BAND_MAX_HZ} disabled={listener} value={bandHighHz} onCommit={setBandHighHz} />
                {rangeNote(bandLowHz, bandHighHz, "Hz") ? (
                  <span className="basis-full text-[11px] text-amber" role="alert">
                    {rangeNote(bandLowHz, bandHighHz, "Hz")}
                  </span>
                ) : null}
              </Field>
              <Field
                label="Copies needed to confirm a call"
                hint={
                  listener
                    ? "Set on the listener with --copies (shown here as it reports it)."
                    : "Independent copies before a call is confirmed and sent to your logger. Calls in Master.scp need one."
                }
              >
                <NumberInput className="w-16" label="Copies" min={1} max={COPIES_MAX} disabled={listener} value={copies} onCommit={setCopies} />
              </Field>
              <Field label="Master.scp" hint="The MASTER.SCP list of active contest calls. Use it to check decoded callsigns. FathomCW keeps your local copy and never downloads the file.">
                {listener ? <span className="text-xs text-muted">Set on the listener with --master-scp.</span> : null}
                <Button size="sm" variant="outline" disabled={listener} onClick={() => masterRef.current?.click()}>
                  {masterText ? `${masterName} · ${masterCalls.toLocaleString()} calls` : "Load Master.scp"}
                </Button>
                {masterText ? (
                  <Button
                    size="sm"
                    variant="outline"
                    onClick={() => {
                      setMasterText("")
                      setMasterName("")
                      setMasterError("")
                    }}
                  >
                    Unload
                  </Button>
                ) : null}
                <input
                  ref={masterRef}
                  className="hidden"
                  type="file"
                  aria-label="Master.scp file"
                  accept=".scp,.txt,text/plain"
                  onChange={(event) => {
                    const file = event.target.files?.[0]
                    if (file) void takeMaster(file)
                    event.target.value = ""
                  }}
                />
                {masterError ? (
                  <span role="alert" className="basis-full text-xs text-rose-400">
                    {masterError}
                  </span>
                ) : null}
              </Field>
            </Group>
          </>
        ) : null}
        {settingsTab === "spots" ? (
          <>
            <Group title="Spot list">
              <Field label="Remove spots after (minutes)" hint="A spot leaves the list this long after it was last heard.">
                <NumberInput className="w-16" label="Spot lifetime minutes" min={1} max={SPOT_TTL_MAX_MIN} value={spotTtlMin} onCommit={setSpotTtlMin} />
              </Field>
              <Field label="CQ only">
                <input type="checkbox" aria-label="CQ only" checked={prefs.cqOnly} onChange={(event) => setPref("cqOnly", event.target.checked)} />
              </Field>
              <Field label="Minimum SNR (dB)" hint="Hide spots weaker than this.">
                <NumberInput className="w-16" label="Minimum SNR" min={0} max={SNR_MAX_DB} value={prefs.minSnrDb} onCommit={(db) => setPref("minSnrDb", db)} />
              </Field>
              <Field label="Speed range (WPM)" hint="0 = no limit on that side.">
                <NumberInput className="w-16" label="Minimum WPM" min={0} max={WPM_MAX} value={prefs.wpmMin} onCommit={(wpm) => setPref("wpmMin", wpm)} />
                –
                <NumberInput className="w-16" label="Maximum WPM" min={0} max={WPM_MAX} value={prefs.wpmMax} onCommit={(wpm) => setPref("wpmMax", wpm)} />
                {rangeNote(prefs.wpmMin, prefs.wpmMax, "WPM") ? (
                  <span className="basis-full text-[11px] text-amber" role="alert">
                    {rangeNote(prefs.wpmMin, prefs.wpmMax, "WPM")}
                  </span>
                ) : null}
              </Field>
            </Group>
            <Group title="Clicks">
              <Field label="Single click" hint="On a trace, a label, or a spot. Enter always tunes.">
                <select className={sel} aria-label="Single click" value={prefs.click} onChange={(event) => setPref("click", event.target.value as Prefs["click"])}>
                  <option value="tune">Tune the radio</option>
                  <option value="follow">Select only (double-click tunes)</option>
                </select>
              </Field>
              <Field label="Double click" hint="On a station whose call is known. FathomLogger opens it for review, and nothing is logged until you save it there.">
                <select className={sel} aria-label="Double click" value={prefs.doubleClick} onChange={(event) => setPref("doubleClick", event.target.value as Prefs["doubleClick"])}>
                  <option value="tune">Tune the radio</option>
                  <option value="log">Tune and open in FathomLogger</option>
                </select>
              </Field>
            </Group>
            <p className="text-xs text-muted">The watch list and its alerts are under Station.</p>
          </>
        ) : null}
        {settingsTab === "waterfall" ? (
          <>
          <Group title="Waterfall">
            <Field label="Palette" hint="Load your own as a JSON list of hex colors, weakest first.">
              <div className="flex flex-col gap-1.5">
                <select
                  className={sel}
                  aria-label="Palette"
                  value={palette.id}
                  onChange={(event) => setWaterfall((view) => ({ ...view, palette: event.target.value }))}
                >
                  {[...BUILT_IN_PALETTES, ...userPalettes].map((option) => (
                    <option key={option.id} value={option.id}>
                      {option.name}
                    </option>
                  ))}
                </select>
                <div className="h-2.5 w-full rounded-sm" style={{ background: paletteGradient(palette.colors) }} data-testid="palette-preview" />
                <div className="flex gap-2 text-xs">
                  <label className="cursor-pointer text-amber underline">
                    Load…
                    <input
                      type="file"
                      accept=".json,application/json"
                      className="hidden"
                      aria-label="Load palette"
                      onChange={(event) => {
                        const file = event.target.files?.[0]
                        event.target.value = ""
                        if (file) void file.text().then((text) => addPalettes(text, file.name.replace(/\.json$/i, "")))
                      }}
                    />
                  </label>
                  {userPalettes.some((option) => option.id === palette.id) ? (
                    <button type="button" className="text-muted underline" onClick={() => removePalette(palette.id)}>
                      Remove
                    </button>
                  ) : null}
                </div>
                {paletteError ? <p className="text-xs text-red-300">{paletteError}</p> : null}
              </div>
            </Field>
            <Field
              label="Auto levels (track the noise floor)"
              hint={`Keeps the noise near black and adjusts as the band changes. The levels below are then dB above the noise${noiseShown !== null ? ` (now ${noiseShown.toFixed(0)} dBFS)` : ""}.`}
            >
              <input type="checkbox" aria-label="Follow the noise" checked={waterfall.autoRange} onChange={(event) => setAutoRange(event.target.checked)} />
            </Field>
            <DbRange
              label="Waterfall levels"
              auto={waterfall.autoRange}
              low={waterfall.autoRange ? waterfall.wfAutoMinDb : waterfall.wfMinDb}
              high={waterfall.autoRange ? waterfall.wfAutoMaxDb : waterfall.wfMaxDb}
              onChange={(low, high) =>
                setWaterfall((view) => (view.autoRange ? { ...view, wfAutoMinDb: low, wfAutoMaxDb: high } : { ...view, wfMinDb: low, wfMaxDb: high }))
              }
            />
            <Field label="Frame rate" hint="How often the waterfall and spectrum are redrawn. Match display uses the monitor's own refresh rate. The desktop app starts at 30 fps, because redrawing can take a whole core on older graphics; a lower cap saves power on long unattended runs or a Pi. Scroll speed is the lines per second below.">
              <select className={sel} aria-label="Frame rate" value={prefs.maxFps} onChange={(event) => setPrefs((old) => ({ ...old, maxFps: Number(event.target.value), maxFpsSet: true }))}>
                {FPS_CHOICES.map((fps) => (
                  <option key={fps} value={fps}>
                    {fps === 0 ? "Match display" : `${fps} fps`}
                  </option>
                ))}
              </select>
            </Field>
            <Field
              label="Drawing"
              hint={`What draws the waterfall. Auto uses the GPU unless it is a software renderer or slower than the CPU; a lost GPU context switches to the CPU without losing the picture. ${rendererLine(renderer)}`}
            >
              <select className={sel} aria-label="Waterfall drawing" value={prefs.waterfallRenderer} onChange={(event) => setPref("waterfallRenderer", event.target.value as WaterfallRenderer)}>
                <option value="auto">Auto</option>
                <option value="gpu">GPU (WebGL2)</option>
                <option value="cpu">CPU</option>
              </select>
            </Field>
            <Field label="Waterfall history (lines)">
              <input className={`${inputClass} w-20 font-mono`} inputMode="numeric" aria-label="History" value={waterfall.history} onChange={(event) => setWaterfall((view) => ({ ...view, history: Math.min(2000, Math.max(60, Number(event.target.value) || 60)) }))} />
            </Field>
          </Group>
          <Group title="Spectrum">
            <Field label="Show spectrum" hint="The strip above the waterfall.">
              <input type="checkbox" aria-label="Show spectrum" checked={prefs.showSpectrum} onChange={(event) => setPref("showSpectrum", event.target.checked)} />
            </Field>
            <DbRange
              label="Spectrum scale"
              auto={waterfall.autoRange}
              low={waterfall.autoRange ? waterfall.specAutoMinDb : waterfall.specMinDb}
              high={waterfall.autoRange ? waterfall.specAutoMaxDb : waterfall.specMaxDb}
              onChange={(low, high) =>
                setWaterfall((view) => (view.autoRange ? { ...view, specAutoMinDb: low, specAutoMaxDb: high } : { ...view, specMinDb: low, specMaxDb: high }))
              }
            />
            <Field label="Fill under the trace">
              <input type="checkbox" aria-label="Fill under the trace" checked={waterfall.specFill} onChange={(event) => setWaterfall((view) => ({ ...view, specFill: event.target.checked }))} />
            </Field>
            <Field label="Averaging" hint="Lines averaged into the trace. 1 is off.">
              <div className="flex items-center gap-2">
                <input type="range" min="1" max="20" step="1" aria-label="Averaging" value={waterfall.averaging} onChange={(event) => setWaterfall((view) => ({ ...view, averaging: Number(event.target.value) }))} />
                <span className="w-6 font-mono text-xs">{waterfall.averaging}</span>
              </div>
            </Field>
            <Field label="Peak hold" hint="A second trace that holds each peak and falls slowly.">
              <div className="flex items-center gap-2">
                <input type="checkbox" aria-label="Peak hold" checked={waterfall.peakHold} onChange={(event) => setWaterfall((view) => ({ ...view, peakHold: event.target.checked }))} />
                <select className={sel} aria-label="Peak fall" value={waterfall.peakDecayDb} disabled={!waterfall.peakHold} onChange={(event) => setWaterfall((view) => ({ ...view, peakDecayDb: Number(event.target.value) }))}>
                  {[2, 5, 10, 20, 40].map((rate) => (
                    <option key={rate} value={rate}>
                      falls {rate} dB/s
                    </option>
                  ))}
                </select>
              </div>
            </Field>
            <Field label="Peak SNR chart" hint="A small chart of the Listen slice's peak signal over the noise, second by second, for the last five minutes. Mark drops A, B, … so you can compare antennas or settings. Live input only: it measures the Listen slice, or on I/Q before there is one, the station you follow.">
              <input type="checkbox" aria-label="Show peak SNR chart" checked={waterfall.snrChart} onChange={(event) => setWaterfall((view) => ({ ...view, snrChart: event.target.checked }))} />
            </Field>
          </Group>
          <Group title="Display FFT">
            <p className="text-xs text-muted">These change only the picture of live input, never what is decoded.</p>
            <Field label="FFT size" hint={`A longer FFT draws narrower, sharper traces but blurs fast keying.${analysis ? ` Input: ${(analysis.sampleRate / 1000).toFixed(analysis.sampleRate % 1000 ? 1 : 0)} kHz.` : ""}`}>
              <select className={sel} aria-label="FFT size" value={waterfall.fftSize} onChange={(event) => setWaterfall((view) => ({ ...view, fftSize: Number(event.target.value) }))}>
                {FFT_SIZES.map((size) => (
                  <option key={size} value={size}>
                    {size === 0 ? "Automatic (2 to 4 Hz)" : `${size >= 1024 ? `${size / 1024}k` : size}${analysis?.sampleRate ? ` · ${binLabel(analysis.sampleRate, size)}` : ""}`}
                  </option>
                ))}
              </select>
            </Field>
            <Field label="Window" hint="How each FFT is tapered. Low-sidelobe windows keep loud signals from spilling over weak ones.">
              <select className={sel} aria-label="FFT window" value={waterfall.fftWindow} onChange={(event) => setWaterfall((view) => ({ ...view, fftWindow: event.target.value as FftWindow }))}>
                {FFT_WINDOWS.map((option) => (
                  <option key={option.id} value={option.id}>
                    {option.label}
                  </option>
                ))}
              </select>
            </Field>
            <Field label="Scroll speed (lines/s)" hint="Waterfall lines per second. Lower scrolls slower and keeps more time on screen.">
              <div className="flex items-center gap-2">
                <input type="range" min={MIN_LINE_RATE} max={MAX_LINE_RATE} step="1" aria-label="Lines per second" value={waterfall.rate} onChange={(event) => setWaterfall((view) => ({ ...view, rate: Number(event.target.value) }))} />
                <span className="w-12 font-mono text-xs">{waterfall.rate}/s</span>
              </div>
            </Field>
            <Field label="Picture smoothing" hint="Darkens and calms the noise so weak traces stand out. It works on the picture only; decoding hears the radio as it is.">
              <select className={sel} aria-label="Display noise reduction" value={waterfall.displayNr} onChange={(event) => setWaterfall((view) => ({ ...view, displayNr: event.target.value as DisplayNr }))}>
                {DISPLAY_NR_LEVELS.map((level) => (
                  <option key={level} value={level}>
                    {level[0].toUpperCase() + level.slice(1)}
                  </option>
                ))}
              </select>
            </Field>
            <Field label="Darken key clicks" hint="Dims the wide haze that hard keying puts beside a loud station. Stations in it stay as bright as they are. It works on the picture only.">
              <input type="checkbox" aria-label="Darken key clicks" checked={waterfall.hideClicks} onChange={(event) => setWaterfall((view) => ({ ...view, hideClicks: event.target.checked }))} />
            </Field>
          </Group>
          <Group title="Stations and use of the band">
            <Field label="Stations from FathomLogger" hint="Marks the logger's spots on the waterfall: green for a station heard here, blue with a dashed line for one that others reported. ★ is new and • is needed. Only in the desktop app.">
              <input type="checkbox" aria-label="Stations from FathomLogger" checked={prefs.markers} onChange={(event) => setPref("markers", event.target.checked)} />
            </Field>
            <Field label="Follow the station I pick in another Fathom app" hint="Selects it on the waterfall when it is copied here. It never tunes or sends, and it is off in an unassisted entry. Only in the desktop app.">
              <input type="checkbox" aria-label="Follow the station I pick in another Fathom app" checked={prefs.followPicks} onChange={(event) => setPref("followPicks", event.target.checked)} />
            </Field>
            <Field label="Speed and strength on labels">
              <input type="checkbox" aria-label="Speed and strength on labels" checked={prefs.labelDetail} onChange={(event) => setPref("labelDetail", event.target.checked)} />
            </Field>
            <Field label="Use of the band" hint="A strip under the live waterfall shows how much of the time each frequency had a signal over about 10 minutes, with clear stretches in green. A button goes to the nearest clear one.">
              <input type="checkbox" aria-label="Use of the band" checked={prefs.occupancy} onChange={(event) => setPref("occupancy", event.target.checked)} />
            </Field>
          </Group>
          <Group title="Band plan">
            <Field label="Band plan" hint="Faint lines at band edges, the end of the CW segment, QRP and FT8 frequencies, and NCDXF beacons.">
              <input type="checkbox" aria-label="Show band plan" checked={prefs.bandPlan} onChange={(event) => setPref("bandPlan", event.target.checked)} />
            </Field>
            <Field label="Band plan region" hint="Sets where the CW segment ends on each band. Contest runs CW up to the FT8 frequency.">
              <select
                className={inputClass}
                aria-label="Band plan region"
                value={prefs.planRegion}
                onChange={(event) => setPref("planRegion", event.target.value as PlanRegion)}
              >
                {PLAN_REGIONS.map((region) => (
                  <option key={region.id} value={region.id}>
                    {region.label}
                  </option>
                ))}
              </select>
            </Field>
            <Field
              label="Decode only CW segments"
              hint={`Drop stations above the CW end of the band (FT8, RTTY, phone): no label, copy, spot, alert${listener ? "" : ", telnet spot or PSK Reporter report"}. 60 m, 2 m and frequencies outside the bands are kept.${listener ? " The listener's own telnet port is not filtered." : ""}`}
            >
              <input type="checkbox" aria-label="Decode only CW segments" checked={prefs.cwOnly} onChange={(event) => setPref("cwOnly", event.target.checked)} />
            </Field>
            <Field label="US license edges" hint="Also mark where US General CW starts (Extra only below it) on 80, 40, 20 and 15 m.">
              <input type="checkbox" aria-label="US license edges" checked={prefs.usEdges} disabled={!prefs.bandPlan} onChange={(event) => setPref("usEdges", event.target.checked)} />
            </Field>
          </Group>
          </>
        ) : null}
        {settingsTab === "contest" ? (
          <>
            <Group title="Dupes and multipliers">
              <p className="mb-2 text-xs text-muted">
                Spots and waterfall labels show <span className="text-ink/40 line-through">dupes</span> faded and{" "}
                <span className="font-bold text-rose-400">new multipliers</span> in red. Press W to mark the followed call worked by hand.
              </p>
              <Field label="Multipliers" hint="Country and zone need a cty.dat file. WPX needs nothing.">
                <select className={sel} aria-label="Multipliers" value={prefs.contestMults} onChange={(event) => setPref("contestMults", event.target.value as Prefs["contestMults"])}>
                  <option value="none">None (dupes only)</option>
                  <option value="dxcc-band">Country per band (ARRL DX)</option>
                  <option value="zone-band">CQ zone per band</option>
                  <option value="cqww">Country and zone per band (CQ WW)</option>
                  <option value="wpx">Prefix once (CQ WPX)</option>
                </select>
              </Field>
              <Field label="Dupes" hint="Most contests count each band again.">
                <select className={sel} aria-label="Dupe rule" value={prefs.contestDupes} onChange={(event) => setPref("contestDupes", event.target.value as Prefs["contestDupes"])}>
                  <option value="band">Once per band</option>
                  <option value="contest">Once per contest</option>
                </select>
              </Field>
              <Field label="cty.dat" hint="A cty.dat country file. Load it from disk; FathomCW never downloads it.">
                <Button size="sm" variant="outline" onClick={() => ctyRef.current?.click()}>
                  {cty ? `${cty.entities} countries loaded` : "Load cty.dat"}
                </Button>
                {cty ? (
                  <Button size="sm" variant="outline" onClick={() => setCtyText("")}>
                    Unload
                  </Button>
                ) : null}
                <input
                  ref={ctyRef}
                  className="hidden"
                  type="file"
                  aria-label="cty.dat file"
                  accept=".dat,.txt,text/plain"
                  onChange={(event) => {
                    const file = event.target.files?.[0]
                    if (file) void takeCty(file)
                    event.target.value = ""
                  }}
                />
              </Field>
              {prefs.contestMults !== "none" && prefs.contestMults !== "wpx" && !cty ? (
                <p className="text-xs text-amber">Load cty.dat to see country and zone multipliers.</p>
              ) : null}
            </Group>
            <Group title="Your log">
              <Field label="Worked" hint="Import an ADIF or Cabrillo file. Importing again adds only what is new.">
                <span className="font-mono text-xs" data-testid="log-count">
                  {contestLog.length} {contestLog.length === 1 ? "contact" : "contacts"}
                </span>
                <Button size="sm" variant="outline" onClick={() => logRef.current?.click()}>
                  Import log
                </Button>
                <Button
                  size="sm"
                  variant={clearArmed ? "default" : "outline"}
                  disabled={!contestLog.length}
                  onClick={() => {
                    if (!clearArmed) {
                      setClearArmed(true)
                      window.setTimeout(() => setClearArmed(false), 4000)
                      return
                    }
                    setContestLog([])
                    setClearArmed(false)
                  }}
                >
                  {clearArmed ? "Click again to clear" : "Clear log"}
                </Button>
                <input
                  ref={logRef}
                  className="hidden"
                  type="file"
                  aria-label="Log file"
                  accept=".adi,.adif,.log,.cbr,.txt,text/plain"
                  onChange={(event) => {
                    const file = event.target.files?.[0]
                    if (file) void takeLog(file)
                    event.target.value = ""
                  }}
                />
              </Field>
              {shell ? (
                <>
                  <Field
                    label="Logger contacts"
                    hint="Add each contact as your logger logs it. Turn on the logger's UDP contact broadcast and point it at the address below (12060 is the usual port). Only listens; nothing is sent."
                  >
                    <input type="checkbox" aria-label="Listen for logger contacts" checked={prefs.contactLogListen} onChange={(event) => setPref("contactLogListen", event.target.checked)} />
                    <input
                      className={`${inputClass} w-40 font-mono`}
                      aria-label="Logger broadcast address"
                      value={contactLogTyped}
                      onChange={(event) => setContactLogTyped(event.target.value)}
                      onBlur={() => setPref("contactLogAddress", contactLogTyped.trim() || "127.0.0.1:12060")}
                    />
                  </Field>
                  {prefs.contactLogListen && contactLogStatus ? (
                    <p className={`text-xs ${contactLogStatus.error ? "text-rose-400" : "text-muted"}`}>
                      {contactLogStatus.error
                        ? contactLogStatus.error
                        : contactLogStatus.listening
                          ? `Listening on ${contactLogStatus.address} · ${contactLogStatus.received} from the logger`
                          : "Starting…"}
                    </p>
                  ) : null}
                </>
              ) : null}
            </Group>
            <Group title="Clicking a call">
              <p className="text-xs text-muted">
                Clicking a call (on the waterfall, in Spots, or in the tuned station's copy) sends the skimmer click line to
                loggers on the spot port, so a logger that reads it can put the call in its entry window. Clicking a report or
                serial number in the copy copies it with cut numbers spelled out (5NN → 599, 1TT → 100).
              </p>
            </Group>
          </>
        ) : null}
        {settingsTab === "bookmarks" ? (
          <Group title="Bookmarks">
            <p className="mb-2 text-xs text-muted">
              Press B to bookmark the station you are following (or where the radio is listening). Bookmarks show as flags on
              the waterfall; click one to tune there.
            </p>
            <div className="mb-3">
              <Button size="sm" variant="outline" onClick={bookmarkHere}>
                Bookmark here
              </Button>
            </div>
            {prefs.bookmarks.length ? (
              <table className="w-full text-sm" aria-label="Bookmark list">
                <tbody>
                  {prefs.bookmarks.map((bookmark) => (
                    <tr key={bookmark.khz} className="border-t border-line/60">
                      <td className="py-1 pr-2 font-mono text-xs">{bookmark.khz.toFixed(1)}</td>
                      <td className="py-1 pr-2">
                        <input
                          className={`${inputClass} w-full`}
                          aria-label={`Name for ${bookmark.khz.toFixed(1)} kHz`}
                          value={bookmark.label}
                          onChange={(event) => setPref("bookmarks", renameBookmark(prefs.bookmarks, bookmark.khz, event.target.value))}
                        />
                      </td>
                      <td className="whitespace-nowrap py-1 text-right">
                        <Button size="sm" variant="outline" onClick={() => void goBookmark(bookmark.khz)}>
                          Tune
                        </Button>{" "}
                        <Button
                          size="sm"
                          variant="outline"
                          aria-label={`Delete bookmark ${bookmark.khz.toFixed(1)} kHz`}
                          onClick={() => setPref("bookmarks", removeBookmark(prefs.bookmarks, bookmark.khz))}
                        >
                          Delete
                        </Button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : (
              <p className="text-sm text-muted">No bookmarks yet.</p>
            )}
            <h3 className="mb-1 mt-5 text-sm font-medium">Calling frequencies and beacons</h3>
            <p className="mb-2 text-xs text-muted">
              Where low-power CW stations call, and where the NCDXF beacons send. A guide: check your own band plan. The radio keeps its
              mode and offset, and the signal lands at your pitch.
            </p>
            <table className="w-full text-sm" aria-label="Calling frequencies and beacons">
              <tbody>
                {[...CALLING, ...NCDXF.map((khz) => ({ band: bandOf(khz), khz, note: "NCDXF beacons" }))].map((preset) => (
                  <tr key={preset.khz} className="border-t border-line/60">
                    <td className="py-1 pr-2 font-mono text-xs">{preset.khz.toFixed(1)}</td>
                    <td className="py-1 pr-2 text-xs">
                      {preset.band} m. {preset.note}
                    </td>
                    <td className="py-1 text-right">
                      <Button size="sm" variant="outline" aria-label={`Tune ${preset.khz.toFixed(1)} kHz`} onClick={() => void goBookmark(preset.khz)}>
                        Tune
                      </Button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
            <div className="mt-3 flex flex-wrap items-center gap-2 text-sm">
              <select className={sel} aria-label="Beacon to follow" value={beaconChoice} onChange={(event) => setBeaconChoice(event.target.value)}>
                {BEACON_CALLS.map((call) => <option key={call} value={call}>{call}, {BEACONS[call]}</option>)}
              </select>
              <Button size="sm" variant="outline" disabled={noRadioToMove || sendOpen} onClick={() => followBeacon(beacon === beaconChoice ? "" : beaconChoice)}>
                {beacon === beaconChoice ? "Stop following" : "Follow"}
              </Button>
              <p className="basis-full text-xs text-muted">
                Tunes the radio to each band when that beacon has its turn there: five bands in 50 seconds, every three minutes. It goes by
                this computer's clock. Tuning the radio yourself or opening Send ends it.
              </p>
            </div>
          </Group>
        ) : null}
        {settingsTab === "display" ? (
          <>
            <Group title="Look">
              <Field
                label="Theme"
                hint={prefs.theme === "system" ? describeSystemTheme(systemTheme) : prefs.theme === "night" ? "Night keeps everything red for a dark shack." : undefined}
              >
                <select className={sel} aria-label="Theme" value={prefs.theme} onChange={(event) => setPref("theme", event.target.value as Prefs["theme"])}>
                  {THEME_GROUPS.map((g) => (
                    <optgroup key={g.label} label={g.label}>
                      {g.themes.map((t) => <option key={t} value={t}>{themeLabel(t)}</option>)}
                    </optgroup>
                  ))}
                </select>
              </Field>
              {shell ? <StationOffer className="mb-3" ask={stationIdentity} own={{ theme: isThemeName(prefs.theme) ? prefs.theme : "system" }} onUse={({ theme }) => theme && setPref("theme", theme)} /> : null}
              {zoom ? (
                <Field label="Size of the contents" hint="Ctrl with +, - and 0 does the same.">
                  <ZoomControl zoom={zoom} />
                </Field>
              ) : null}
              <Field label="Text size">
                <select className={sel} aria-label="Text size" value={prefs.textScale} onChange={(event) => setPref("textScale", Number(event.target.value))}>
                  <option value="0.9">Small</option>
                  <option value="1">Normal</option>
                  <option value="1.15">Large</option>
                  <option value="1.3">Extra large</option>
                </select>
              </Field>
              <Field label="Decoded text size (px)">
                <input type="range" min="11" max="24" step="1" aria-label="Copy text size" value={prefs.copyPx} onChange={(event) => setPref("copyPx", Number(event.target.value))} />
                <span className="font-mono text-xs">{prefs.copyPx}</span>
              </Field>
              <Field label="UTC seconds">
                <input type="checkbox" aria-label="UTC seconds" checked={prefs.utcSeconds} onChange={(event) => setPref("utcSeconds", event.target.checked)} />
              </Field>
            </Group>
            <Group title="Layout">
              <ArrangePanels set={PANELS} all={space} onChange={setSpace} without="Without it, the waterfall stands beside the spots." />
              <Field label="Spots pane">
                <select className={sel} aria-label="Spots side" value={prefs.spotsSide} onChange={(event) => setPref("spotsSide", event.target.value as Prefs["spotsSide"])}>
                  <option value="right">Right</option>
                  <option value="left">Left</option>
                </select>
                <select className={sel} aria-label="Spots width" value={prefs.spotsWidth} onChange={(event) => setPref("spotsWidth", event.target.value as Prefs["spotsWidth"])}>
                  <option value="narrow">Narrow</option>
                  <option value="normal">Normal</option>
                  <option value="wide">Wide</option>
                </select>
              </Field>
              <Field label="Decoded text per station" hint="The cards of decoded text under the spots, one per station.">
                <input type="checkbox" aria-label="Show copy cards" checked={prefs.showCopy} onChange={(event) => setPref("showCopy", event.target.checked)} />
              </Field>
            </Group>
            <Group title="Start-up">
              <Field label="Start in">
                <select className={sel} aria-label="Open in" value={prefs.startMode} onChange={(event) => setPref("startMode", event.target.value as Prefs["startMode"])}>
                  <option value="last">Last used</option>
                  <option value="live">Live</option>
                  <option value="offline">Recording</option>
                </select>
              </Field>
              <Field label="Start listening at launch" hint="Listen as soon as FathomCW opens in Live.">
                <input type="checkbox" aria-label="Start the input at launch" checked={prefs.autoStart} onChange={(event) => setPref("autoStart", event.target.checked)} />
              </Field>
            </Group>
          </>
        ) : null}
        {settingsTab === "backup" ? (
          <Group title="Backup">
            <p className="mb-3 text-xs text-muted">
              Everything on these tabs, your input choice, and band memory, in one file. Use it to move to another computer. The listener API token is left out.
            </p>
            <div className="flex flex-wrap gap-2">
              <Button
                size="sm"
                variant="outline"
                onClick={() => downloadText(`fathom-settings-${utcDate()}.json`, JSON.stringify(exportSettings(localStorage), null, 2), "application/json")}
              >
                Export settings
              </Button>
              <Button size="sm" variant="outline" onClick={() => backupRef.current?.click()}>
                Import settings
              </Button>
              <Button size="sm" variant="ghost" onClick={() => resetSettings()}>
                Reset to defaults
              </Button>
              <input
                ref={backupRef}
                className="hidden"
                type="file"
                accept=".json,application/json"
                aria-label="Settings file"
                onChange={(event) => {
                  const file = event.target.files?.[0]
                  if (file) void importBackup(file)
                  event.target.value = ""
                }}
              />
            </div>
            {backupNote ? <p className="mt-3 text-xs text-ink">{backupNote}</p> : null}
          </Group>
        ) : null}
        {settingsTab === "diagnostics" && hasTauri() ? (
          <Group title="Going offline">
            <label className="flex items-center gap-2 text-sm">
              <input type="checkbox" role="switch" checked={offline} onChange={(event) => void changeOffline(event.target.checked)} />
              Keep off the internet
            </label>
            <p className="mt-2 text-xs text-muted">
              Pauses PSK Reporter and the look for new versions. What is on stays chosen. Copying, sending, the radio, the spot port and receivers on your own network go on.
            </p>
            {offlineError ? <p role="alert" className="mt-2 text-xs text-red-300">{offlineError}</p> : null}
          </Group>
        ) : null}
        {settingsTab === "diagnostics" && hasTauri() ? (
          <Group title="New versions">
            <UpdatePanel {...updates} />
          </Group>
        ) : null}
        {settingsTab === "diagnostics" ? (
          <Group title="Diagnostics">
            <p className="mb-3 text-xs text-muted">
              What the live decoder, the radio link and the spot port are doing, with the newest log lines. Copy it into a report. It refreshes every two seconds while this tab is open.
            </p>
            <div className="mb-2 flex flex-wrap gap-2">
              <Button
                size="sm"
                variant="outline"
                onClick={() => {
                  void navigator.clipboard
                    .writeText(diagText)
                    .then(() => setDiagCopied(true))
                    .catch(() => setDiagCopied(false))
                }}
              >
                {diagCopied ? "Copied" : "Copy"}
              </Button>
              <Button size="sm" variant="ghost" onClick={() => downloadText(`fathom-diagnostics-${utcDate()}.txt`, diagText, "text/plain")}>
                Save as file
              </Button>
              {hasTauri() ? (
                <>
                  <Button size="sm" variant="ghost" onClick={() => showFolder("log")}>Open the log folder</Button>
                  <Button size="sm" variant="ghost" onClick={() => showFolder("settings")}>Open the settings folder</Button>
                </>
              ) : null}
            </div>
            {folderError ? <p role="alert" className="mb-2 text-xs text-red-300">{folderError}</p> : null}
            <pre aria-label="Diagnostics" className="max-h-[60vh] overflow-auto whitespace-pre-wrap rounded border border-white/10 bg-black/20 p-2 font-mono text-[11px] text-ink">
              {diagText || "Collecting…"}
            </pre>
          </Group>
        ) : null}
      </Drawer>
      <HelpOverlay open={helpOpen} onClose={closeHelp} listener={listener} desktop={shell} />
      {recentOpen ? (
        <RecentCopy kept={recentSeconds} clips={recentClips} keep={listener ? listenerHealth?.recent?.keepMinutes ?? 0 : keepMinutes} onKeep={listener ? undefined : changeKeep} liveCalls={new Set(confirmedCalls)} followedHz={followedRf} options={{ copies, masterText, iqBalance }} onClose={closeRecent} />
      ) : null}
      {practiceOpen ? <Practice live={live} listener={listener} onClose={closePractice} /> : null}
      <ContextMenu menu={menu} onClose={closeMenu} />
    </div>
  )
}

const RIG_POLL_MS = 250
interface LiveCapture {
  /** The browser input's graph. With the shell's capture, `context`, `node` and `monitor` are Listen's player instead (or null). */
  stream: MediaStream | null
  context: AudioContext | null
  source: MediaStreamAudioSourceNode | null
  node: AudioWorkletNode | null
  monitor: AudioMonitor | null
  /** Listen's slice, demodulated on this thread while Listen is on, and the port its frames arrive on (browser input). */
  slice: ListenSlice | null
  sliceTap: MessagePort | null
  /** The shell's own capture (desktop window). `context`/`node`/`monitor` are then Listen's player, if any. */
  native: NativeCapture | null
  sampleRate: number
  workers: readonly Worker[]
  tap: MessagePort | null
  iq: boolean
}

type LiveMessage = {
  type?: string
  source?: string
  sourceState?: string
  dialKhz?: number
  tune?: { sideband?: string; dial?: string }
  analysis?: Analysis
  update?: {
    bins?: number
    binHz?: number
    freqMinHz?: number
    sampleRate?: number
    dialKhz?: number
    columns?: { db: number[] }[]
    channels?: Analysis["channels"]
    spots?: Analysis["spots"]
    dbMin?: number
    dbMax?: number
  }
  band?: unknown
}

function downloadText(name: string, text: string, type: string) {
  const url = URL.createObjectURL(new Blob([text], { type }))
  const link = document.createElement("a")
  link.href = url
  link.download = name
  link.click()
  URL.revokeObjectURL(url)
}

function utcDate() {
  return new Date().toISOString().slice(0, 10).replace(/-/g, "")
}

function postListener(body: object) {
  const headers: Record<string, string> = { "content-type": "application/json" }
  const token = apiToken()
  if (token) headers["x-api-token"] = token
  void fetch("/api/listener", { method: "POST", headers, body: JSON.stringify(body) }).catch(() => {})
}

function copyStatus(name: string, update: DecodeUpdate) {
  const carriers = `${update.carriers} carrier${update.carriers === 1 ? "" : "s"}`
  if (update.totalSeconds <= 0) return `Decoding ${name} in the background · ${carriers}`
  return `Copying ${name} · ${clock(update.doneSeconds)} of ${clock(update.totalSeconds)} · ${carriers}`
}

function clock(seconds: number) {
  const whole = Math.max(0, Math.round(seconds))
  const minutes = Math.floor(whole / 60)
  const remain = whole % 60
  return `${minutes}:${remain.toString().padStart(2, "0")}`
}

function ModeButton({ active, children, onClick }: { active: boolean; children: string; onClick: () => void }) {
  return (
    <button
      className={`rounded px-3 py-1 text-sm ${active ? "bg-amber text-abyss" : "text-muted"}`}
      onClick={onClick}
      type="button"
    >
      {children}
    </button>
  )
}

function sameMarks(a: LoggerMark[], b: LoggerMark[]): boolean {
  return a.length === b.length && a.every((mark, n) => mark.call === b[n].call && mark.code === b[n].code && mark.khz === b[n].khz)
}
