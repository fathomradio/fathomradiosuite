import { applyTheme, readTheme, type ThemeName } from "@fathom/theme"
import { redact } from "@fathom/ui/support"
import { AppBar, Button, canPicture, Clock, cn, DisplaySettings, RadioPicker, SettingsGroup, SettingsRow, SidePanel, StationOffer, UpdatePanel, useWindowPicture, useZoom, WorkspaceView, type HelpTab } from "@fathom/ui"
import { ALL_COUNT, countedText, PLACES, readCounted, saveCounted, type PlaceFrom } from "./counted.ts"
import { inOrder, readLayout, saveLayout, type Layout, type SortBy } from "./columns.ts"
import { gridTime, noteGrid, readGrids } from "./gridlog.ts"
import { goalsFor, listOf, progressOf, readGoals, type Goal } from "./goals.ts"
import { GoalsPanel } from "./GoalsPanel.tsx"
import { HelpPanel } from "./HelpPanel.tsx"
import { forScript, NO_SCRIPT, rosterFor, type ScriptView } from "./roster.ts"
import { HINTS, LABELS, readTiles, saveTiles, tilesFor } from "./tiles.ts"
import { TilesSection } from "./TilesSection.tsx"
import { Flag } from "./Flag.tsx"
import { ProgramsPanel } from "./ProgramsPanel.tsx"
import { ContactClips, SenderBar, useVoice, VoiceBar, VoicePanel } from "./VoicePanel.tsx"
import { HintList } from "./Hints.tsx"
import { follow as followBands, hintsFor, newTrack, readMuted, saveMuted } from "./hints.ts"
import { type Clip, clipLine, clipsOf, recordingFor, secondsSince } from "./voice.ts"
import { heardFirst, heardHere, judged, nextBest, nextText, passKey, type OwnPlace } from "./rank.ts"
import { ScanBar } from "./ScanBar.tsx"
import { earsText, goOn, readScan, saveScan, start as startScan, step as stepScan, stops, type Scan, type ScanSettings, type Seen, type Step } from "./scan.ts"
import { SpotMenu } from "./SpotMenu.tsx"
import { SpotTiles } from "./SpotTiles.tsx"
import { choiceOf, LOOKS, onRadio, readView, saveView, spotActions, TILE_ENTITY, withChoice, type Choice, type Choices, type SpotAction, type SpotView, type TileEntity } from "./spotview.ts"
import { isDataMode, lineMode, radioTarget, stillTuning, type Asked } from "./tuning.ts"
import { PinnedContact } from "./PinnedContact.tsx"
import { capturePhone } from "./phone.ts"
import { ScoreboardPart, useScoreboard, type BoardState } from "./Scoreboard.tsx"
import { LogFilesPanel } from "./LogFilesPanel.tsx"
import { joined, logFileNote } from "./logfiles.ts"
import { SortHead } from "./SortHead.tsx"
import { LOG_COLUMNS, qslNames, sortRows, type LogColumn, type Sort } from "./sorting.ts"
import { FilterBar } from "./FilterBar.tsx"
import { AntennasPanel } from "./AntennasPanel.tsx"
import { ChancesPanel } from "./ChancesPanel.tsx"
import { ChaserPanel } from "./ChaserPanel.tsx"
import { NearPanel } from "./NearPanel.tsx"
import { OutingsPanel } from "./OutingsPanel.tsx"
import { seedOf } from "./practice-desk.ts"
import { practiceModes } from "./practice-modes.ts"
import { CallFollower } from "./follow-call.ts"
import { busOf, freeSerial, onDial, radioName, type Held, type WaitingLine } from "./two-radios.ts"
import { OtherLine } from "./OtherLine.tsx"
import { PracticeBar } from "./PracticeBar.tsx"
import { Playback } from "./Playback.tsx"
import { ColumnsPanel, SpotPane } from "./SpotPane.tsx"
import { BandMap } from "./BandMap.tsx"
import { BANDS, bandOf, onBand } from "./bandmap.ts"
import { LogMap } from "./LogMap.tsx"
import { fetchedText, RECEPTION_EVERY_MS, RECEPTION_KEY, isKind, KINDS, kindOf, stayText, withClips } from "./activity.ts"
import { historySearch } from "./history.ts"
import { Fragment, useCallback, useEffect, useMemo, useRef, useState, type InputHTMLAttributes, type KeyboardEvent as ReactKeyboardEvent } from "react"
import { createPortal } from "react-dom"

import {
  profileFields,
  type ActivityRow,
  type AwardBoard,
  type AwardRow,
  type AwardSlots,
  type AwardSplit,
  type QslSource,
  type SlotAward,
  type Backend,
  type FilesView,
  type LotwView,
  type AccountView,
  type ServiceTarget,
  type CountedView,
  type CabrilloHeader,
  type EdiHeader,
  type AutoSend,
  type CallAids,
  type FoundStation,
  type LookupSettings,
  type LookupSource,
  type CountryFile,
  type MarathonYear,
  type CardView,
  type QslRoute,
  type CallFiles,
  type Check,
  type ConflictSide,
  type ConfirmedView,
  type ContactEdit,
  type ContactView,
  type Claims,
  type ContestDefinition,
  type ContestSetup,
  type ContestView,
  type Info,
  type ShiftRow,
  type Multiplier,
  type Profile,
  type ProfileEdit,
  type Row,
  type LiveView,
  type ScreensView,
  type SharedLog,
  type ShareView,
  type Member,
  type NearRow,
  type Outing,
  type PlannedPark,
  type SyncTarget,
  type TargetView,
  type Unsent,
} from "./api.ts"
import {
  CONTACT_TABS,
  correctedNote,
  deletedNote,
  editedNote,
  FIX_KINDS,
  fixFrom,
  propagationChoices,
  tabOf,
  withProfile,
  restoredNote,
  undoTarget,
  type FixKind,
} from "./contacts.ts"
import { cardIds, cardTo, confirmedNote, perCardFrom, QSL_LAYOUT_KEY, queueNote, routeName, ROUTES, type QslLayout } from "./qsl.ts"
import {
  COUNTRIES_KEY,
  countryFileNote,
  countryLine,
  countryNews,
  expectedExchange,
  fileNote,
  HISTORY_KEY,
  historyLine,
  NO_AIDS,
  SCP_KEY,
} from "./aids.ts"
import { callsToAsk, SOURCES, earlier, fromService, looksWhole, standardTime, whoSaid, stationParts } from "./lookup.ts"
import { settledNote, sharedLine, sideTitle } from "./shared.ts"
import {
  computerLine, copiesLine, isJoined, keyComes, LIVE_EVERY, liveBadge, liveComputer, liveCopies, liveLine, liveSetup, readShare, saveShare, SHARE_EVERY, SHARE_WAYS,
  shareBadge, shareProblem, shareSetup, spokenCode, withJoined, type Share,
  fromPassed,
  othersHere,
  passedLine,
  toPass,
} from "./share.ts"
import { Scorecard } from "./Scorecard.tsx"
import { onlyWorked, partialNote, SLOT_AWARDS, SLOT_FILTERS, slotQuery, slotsNamed, slotStatus, sourceNote, slotsShown, type SlotFilter } from "./slots.ts"
import { sendable, unsentLine, isService, queueLine, SERVICES } from "./sync.ts"
import {
  DEFAULT_MESSAGES,
  fillMessage,
  fillVoice,
  KIND_NAMES,
  nextSpeed,
  recordingsOf,
  sentMode,
  keyStrip,
  MESSAGE_KEYS,
  messageKindFor,
  practiceMessages,
  readMessages,
  saveMessages,
  type MessageKind,
  type Messages,
  type Filled,
} from "./messages.ts"
import { readUnassisted, turnUnassisted, type Unassisted, unassistedLine } from "./unassisted.ts"
import { askedOf, inContest, slotKey, type SpotStanding } from "./contest-spots.ts"
import { closing, type ContestMode, CqRun, keysOf, nextStep, NO_WORD_MS, PAUSE, SAME_SPOT_HZ, stepWords, TOO_LONG_MS } from "./contest-mode.ts"
import { addParked, operatorName, park, parkedLabel, readParked, saveParked, seatLabel, shiftTimes, type OperatorTotal, type ParkedDraft } from "./operator.ts"
import { markersOf } from "./markers.ts"
import { BESIDE_KM, maybeAlso, withPlace } from "./near.ts"
import { BatteryNote } from "./BatteryNote.tsx"
import { FIELD_KEY, FIELD_MODES, fieldGap, huntable, readFieldMode, type FieldMode } from "./fieldmode.ts"
import { GOAL_KEY, progressLine, readGoal, underway, type OutingGoal } from "./outings.ts"
import { claimedBonus, exchangeToSend, planLine, serialOn, nextRunning, NO_CLAIMS, bandLimitNote, checkNote, definitionNote, multiplied, MULTIPLIERS, rateLine, readContest, saveContest, scoreLine, setupFrom } from "./contest.ts"
import { AlertsPanel } from "./AlertsPanel.tsx"
import { outputsChanged } from "./speech.ts"
import { phoneLines, alertText, choiceFor, hushAlerts, markFor, muteSounds, newAlerts, playAlert, playLogged, playOn, readAlerts, saveAlerts, speakAlert, spokenText, type Fired, type Notice } from "./alerts.ts"
import { ScopedRules } from "./ScopedRules.tsx"
import { applyRules, heardBy, FEEDS, logHunt, ownHunts, readRules, saveRules, type Feed, type Hunt, type OwnHunt, type RosterRow, addIgnore, addWatch, ownFor, type RuleSet } from "./rules.ts"
import { ActivityBars } from "./ActivityBars.tsx"
import { TALK_KEY, talker } from "./talk.ts"
import { bandCounts } from "./activitybars.ts"
import type { LogTotals } from "./heardlist.ts"
import { HeardEntities, Totals } from "./Totals.tsx"
import { setupSteps, type StepPlace } from "./setup.ts"
import { SetupPanel } from "./SetupPanel.tsx"
import { change as changePanel, walk } from "@fathom/ui/panels"
import { PANELS, readButtons, saveButtons, type ButtonId, type PanelId } from "./workspace.ts"
import { ArrangePanel } from "./Workspace.tsx"
import { ConfirmPane } from "./ConfirmPane.tsx"
import { DecoderStrip, SessionPanel } from "./Decoders.tsx"
import { decoderProblem, destinationOf, destinationText } from "./destination.ts"
import { exchangeOf, hear, reportsTo, type Session } from "./decodes.ts"
import { addWaiting, readWaiting, saveWaiting, stillWaiting, USUAL_WAIT, WAIT_MINUTES, waitingNote, type WaitingSpot } from "./waitingspots.ts"
import { PlannedParks } from "./PlannedParks.tsx"
import { ReadyPanel } from "./ReadyPanel.tsx"
import { ScreenFeed } from "./ScreenFeed.tsx"
import { reachOf, withReach, type Reach } from "./reach.ts"
import { readScreens, saveScreens, SCREENS_EVERY, screensLine, wantsMap, type ScreensSetup } from "./screens.ts"
import { QtcPanel } from "./QtcPanel.tsx"
import { ScreensPanel } from "./ScreensPanel.tsx"
import { CardRequest, ListedLine, ListsSection } from "./ListsSection.tsx"
import { bothActive, parkSpotFor, placeGrid, plannedNow, shows, SHOW, type ParkSpot, type Show } from "./activations.ts"
import { type Decode, followedDecoder, followPick, following, modeGroup, appWords, connectedApps, moveSpot, newDrafts, newGrid, spotKey, NO_BUS, PEERS, rigDial, type BusView, type ClusterLink, type DraftRow, type SpotRow } from "./bus.ts"
import { parseLocator } from "@fathom/map/geo"
import {
  evenMhz,
  formatFrequency,
  spotDraft,
  hasEntry,
  changeMode,
  nextLine,
  normalize,
  parseFrequency,
  typingIn,
  utcClock,
  type EntryField,
  type EntryFields,
} from "./entry.ts"
import { windowZoom } from "./zoom.ts"
import { keepUnits, keptUnits, UnitsContext } from "./units.ts"

const KEYS: [string, string][] = [
  ["Type", "Into the call field, unless another field is focused"],
  ["Tab / Shift+Tab", "Call, reports, exchanges, comment, references"],
  ["Enter", "Log the contact, then return to the call field"],
  ["Enter in contest mode", "Send the next message of the contact, and log it at the end. Shift+Enter logs without sending"],
  ["Alt+R", "In contest mode, change between Run (you call CQ) and Search (you answer others)"],
  ["Alt+X", "Change to the entry line of the second radio"],
  ["Enter on a duplicate", "Asks first. Enter again logs it"],
  ["Esc", "Close the window on top. In the entry line, press twice to clear it"],
  ["Ctrl+F", "Search the log"],
  ["Alt+L", "Look up who a call belongs to"],
  ["S", "Settings (when not typing in a field)"],
  ["?", "Help, at these keyboard shortcuts"],
  ["Arrow keys", "Move through the log when it is focused"],
  ["Enter in the log", "Open the selected contact to correct or delete it (or double-click it)"],
  ["Ctrl+Z", "Restore the contact deleted last (when not typing in a field)"],
  ["Ctrl+O", "Change operator. A half-typed contact can be set aside for the one who started it"],
  ["Alt+E", "Put the suggested exchange from call history into Exch rcvd"],
  ["Alt+Up / Alt+Down", "Previous and next spot"],
  ["Ctrl+Enter", "Tune the radio to the selected spot. Without a radio, its frequency is copied"],
  ["Alt+W", "Go to the next panel, when several are shown. Alt+Shift+W goes back"],
  ["Alt+P", "Start a phone contact: keeps the radio's frequency and the time now"],
  ["Alt+Q", "QTC traffic, in a contest that has it"],
  ["Alt+M, right click", "Actions for the selected spot"],
  ["Alt+N", "Mute or unmute every sound of this app"],
  ["Alt+S", "Turn the alert script on or off, once one is chosen"],
  ["Alt+F", "Log files and backup: import, load, export and back up"],
  ["Alt+O", "Stay offline. Pressed again, it opens the switch in Settings"],
  ["F1 to F8", "Send the message on that key: Morse in CW, recordings in phone, text in RTTY and PSK. Fathom Station or the app that holds the transmitter sends it"],
  ["Ctrl+K", "Type a text and send it with Enter, in CW, RTTY and PSK"],
  ["Page Up / Page Down", "In the entry line, CW messages 2 wpm faster or slower from the next one on"],
  ["Esc after a message", "Stop the message or your voice on the air, before clearing the line"],
]

const SETTINGS_TABS = [
  { id: "station", label: "Station" }, { id: "radio", label: "Radio" }, { id: "spots", label: "Spots" }, { id: "online", label: "Online services" },
  { id: "entry", label: "Entry and messages" }, { id: "files", label: "Log files" }, { id: "display", label: "Display" }, { id: "system", label: "System" },
] as const
type SettingsTab = (typeof SETTINGS_TABS)[number]["id"]

/** How long after a message Esc stops it rather than clearing the line. */
const STOP_WINDOW_MS = 60_000
/** How long the other radio gets to end its message before this one may send. */
const NEXT_RADIO_MS = 2_000
const CQ_PAUSE_KEY = "fathomlogger.cqPause"

/** A message ready for the station. */
type Outgoing = { key: string; kind: MessageKind; text: string; label: string; wpm: number | null; /** For a digital message. */ mode?: string; /** The same with another call, for a message that follows it. */ fill?: (call: string) => Filled }

function readCqPause(): number {
  const kept = Number(localStorage.getItem(CQ_PAUSE_KEY) || NaN)
  return kept >= PAUSE.least && kept <= PAUSE.most ? kept : PAUSE.usual
}

const THEME_KEY = "fathomlogger.theme"
/** The most contacts the log lists at once. */
const LOG_SHOWN = 200
/** `local` shows the time here in place of UTC. Contacts are logged in UTC either way. */
const CLOCK_KEY = "fathomlogger.clock"
const BUS_SPOTS_KEY = "fathomlogger.spots.bus"
const PARKS_KEY = "fathomlogger.spots.parks"
const FLORA_KEY = "fathomlogger.spots.wwff"
const KEEP_HEARD_KEY = "fathomlogger.spots.history"
const LOCAL_TIME_KEY = "fathomlogger.pinned.times"
const SPOT_FOLLOW_KEY = "fathomlogger.spots.follow"
const PICK_FOLLOW_KEY = "fathomlogger.suite.follow"
const DECODER_FOLLOW_KEY = "fathomlogger.decoders.follow"
const MODE_GROUPS = ["CW", "Phone", "Digital"]
const FIELD = "h-8 rounded-md border border-line bg-panel px-2 font-mono text-sm text-ink placeholder:text-muted"

export function App({ backend }: { backend: Backend }) {
  const [line, setLine] = useState<EntryFields>(() => nextLine({ freqHz: 14_025_000, mode: "CW", myRef: "" }))
  const [freqText, setFreqText] = useState(() => formatFrequency(14_025_000))
  const [check, setCheck] = useState<Check | null>(null)
  const [rows, setRows] = useState<Row[]>([])
  const [info, setInfo] = useState<Info | null>(null)
  const operator = info?.profile?.operator ?? info?.profile?.call ?? ""
  const [status, setStatus] = useState("")
  const [confirmDupe, setConfirmDupe] = useState(false)
  const [clearArmed, setClearArmed] = useState(false)
  const [searching, setSearching] = useState(false)
  const [query, setQuery] = useState("")
  const [drawer, setDrawer] = useState(false)
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("station")
  const openSettings = (tab: SettingsTab) => {
    setSettingsTab(tab)
    setDrawer(true)
  }
  const [helpAt, setHelpAt] = useState<HelpTab | null>(null)
  const openHelp = (tab: HelpTab | null) => {
    setHelpAt(tab)
    setKeys(true)
  }
  const [toolsOpen, setToolsOpen] = useState(false)
  /** A file is being read into the log. Logging goes on. */
  const [importing, setImporting] = useState(false)
  const sayImporting = () => setStatus("Importing. You can keep logging. If you quit before it ends, import the file again. Contacts already in the log are skipped")
  const [keys, setKeys] = useState(false)
  const [awards, setAwards] = useState(false)
  const [chaserOpen, setChaserOpen] = useState(false)
  const [outingsOpen, setOutingsOpen] = useState(false)
  const [nearOpen, setNearOpen] = useState(false)
  const [chancesOpen, setChancesOpen] = useState(false)
  const [antennasOpen, setAntennasOpen] = useState(false)
  const [antenna, setAntenna] = useState<string | null>(null)
  /** The listed places close to the operator, while at a park. */
  const [beside, setBeside] = useState<NearRow[]>([])
  const [outingGoal, setOutingGoal] = useState<OutingGoal>(() => readGoal(localStorage))
  const [outings, setOutings] = useState<Outing[]>([])
  const [fieldMode, setFieldMode] = useState<FieldMode>(() => readFieldMode(localStorage))
  /** What was already said to be missing, so Enter again logs it. */
  const fieldAsked = useRef("")
  const [correcting, setCorrecting] = useState(false)
  const [qslOpen, setQslOpen] = useState(false)
  const [sharedOpen, setSharedOpen] = useState(false)
  const [contestOpen, setContestOpen] = useState(false)
  const [qtcOpen, setQtcOpen] = useState(false)
  const [activity, setActivity] = useState(false)
  const [seatOpen, setSeatOpen] = useState(false)
  const [parked, setParked] = useState<ParkedDraft[]>(() => readParked(localStorage))
  const [contest, setContest] = useState<ContestSetup | null>(() => readContest(localStorage))
  const [score, setScore] = useState<ContestView | null>(null)
  const [clockHere, setClockHere] = useState(() => localStorage.getItem(CLOCK_KEY) === "local")
  const [clock, setClock] = useState(() => utcClock(new Date()))
  const [theme, setTheme] = useState<ThemeName>(() => readTheme())
  const zoom = useZoom(windowZoom)
  useWindowPicture("fathomlogger", canPicture() ? { take: backend.windowPicture, save: backend.saveWindowPicture } : null, (text) => setStatus(text))
  const [units, setUnits] = useState(keptUnits)
  const [heardBus, setBus] = useState<BusView>(NO_BUS)
  const [followDecoder, setFollowDecoder] = useState(() => localStorage.getItem(DECODER_FOLLOW_KEY) === "on")
  const [transmitter, setTransmitter] = useState<string | null>(null)
  const followed = followDecoder ? followedDecoder(heardBus.decoders ?? [], transmitter) : null
  if (followed !== transmitter) setTransmitter(followed)
  const [unassisted, setUnassisted] = useState<Unassisted>(() => readUnassisted(localStorage, contest))
  const alone = unassisted.on
  /** What the spots bring to the contest, by call, band and mode. */
  const [standings, setStandings] = useState<ReadonlyMap<string, SpotStanding>>(new Map())
  // The one place that every list, map, alert and total takes the spots from.
  const ownBus = useMemo(() => {
    const seen = following(heardBus, followed)
    return alone ? { ...seen, spots: [] } : contest ? { ...seen, spots: inContest(seen.spots, standings) } : seen
  }, [heardBus, followed, alone, contest, standings])
  /** The radio of the line that is typed on. Empty is the logger's own. */
  const [radio, setRadio] = useState("")
  /** The other radio with an entry line, and the line that waits. */
  const [second, setSecond] = useState<string | null>(null)
  const [waiting, setWaiting] = useState<WaitingLine | null>(null)
  /** The serial number that this contact had before the line changed. */
  const [held, setHeld] = useState<Held>(null)
  const bus = useMemo(() => busOf(ownBus, radio), [ownBus, radio])
  const apps = useMemo(() => connectedApps(bus), [bus])
  const messageNow = useRef(ownBus.message)
  messageNow.current = ownBus.message
  const [space, setSpaceNow] = useState(() => PANELS.read(localStorage))
  const setSpace = useCallback((next: typeof space) => {
    PANELS.save(localStorage, next)
    setSpaceNow(next)
  }, [])
  const [buttons, setButtonsNow] = useState(() => readButtons(localStorage))
  const [mapAlone, setMapOpen] = useState(false)
  /** The map stands in place of the log and the spots. */
  const mapOpen = mapAlone && !space.on
  const mapPanel = space.panels.find((panel) => panel.id === "map")!
  /** The map can be seen, there or in a panel. */
  const mapShown = mapOpen || (space.on && mapPanel.shown && !mapPanel.rolled)
  const showMap = (on: boolean) => (space.on ? setSpace(changePanel(space, "map", { shown: on, rolled: false })) : setMapOpen(on))
  const [selectedSpot, selectSpot] = useState<string | null>(null)
  const [useGrid, setUseGrid] = useState(false)
  const [capture, setCapture] = useState<SpotRow | "manual" | null>(null)
  const [spotBand, setSpotBand] = useState("")
  const [view, setViewNow] = useState(() => readView(localStorage))
  const setView = (change: Partial<SpotView>) => {
    const next = { ...view, ...change }
    saveView(localStorage, next)
    setViewNow(next)
  }
  const [choices, setChoices] = useState<Choices>({})
  /** Only the spots, for a small window. Drafting one brings the rest back. */
  const [spotsOnly, setSpotsOnly] = useState(false)
  const [localTime, setLocalTime] = useState(() => localStorage.getItem(LOCAL_TIME_KEY) === "local")
  const [flash, setFlash] = useState("")
  const [menu, setMenu] = useState<{ spot: RosterRow; cell: SortBy; x: number; y: number } | null>(null)
  const [rules, setRules] = useState(() => readRules(localStorage))
  const [rulesOpen, setRulesOpen] = useState<"rules" | "alerts" | "columns" | "parks" | "session" | "entities" | "setup" | "arrange" | "ready" | "screens" | null>(null)
  const [screensSetup, setScreensSetup] = useState(() => readScreens(localStorage))
  const [screens, setScreens] = useState<ScreensView | null>(null)
  const [screensProblem, setScreensProblem] = useState("")
  const chooseScreens = (next: ScreensSetup) => {
    saveScreens(localStorage, next)
    setScreensSetup(next)
  }
  const lookAtScreens = useCallback(() => void backend.screensView().then(setScreens, (e) => setScreensProblem(String(e))), [backend])
  useEffect(() => {
    setScreensProblem("")
    if (!screensSetup.on) {
      setScreens(null)
      void backend.screensStop().catch(() => {})
      return
    }
    let live = true
    let every = 0
    backend.screensStart(screensSetup.address).then(() => {
      if (!live) return
      lookAtScreens()
      every = window.setInterval(lookAtScreens, SCREENS_EVERY * 1000)
    }, (e) => live && setScreensProblem(String(e)))
    return () => { live = false; clearInterval(every) }
  }, [backend, screensSetup.on, screensSetup.address, lookAtScreens])
  // Old spots go even when no new one arrives.
  const minuteNow = clock.slice(0, 5)
  const [ownEntity, setOwnEntity] = useState("")
  const [ownPlace, setOwnPlace] = useState<OwnPlace>(null)
  const ownCall = info?.profile?.call ?? ""
  // Spots get their entity once there is a country file.
  const placed = bus.spots.some((s) => s.entity)
  useEffect(() => {
    if (!ownCall || !placed) return setOwnEntity("")
    let live = true
    backend.callAids(ownCall).then((aids) => {
      if (!live) return
      setOwnEntity(aids.country?.entity ?? "")
      setOwnPlace(aids.country)
    }, (e) => live && setStatus(String(e)))
    return () => { live = false }
  }, [backend, ownCall, placed])
  const [goals, setGoals] = useState(() => readGoals(localStorage))
  const [goalLists, setGoalLists] = useState<Record<string, AwardSlots>>({})
  const goalsWanted = [...new Set(goals.filter((g) => !g.paused).map(listOf))].sort().join(",")
  // Counted again shortly after the log changes, and when Awards closes,
  // which is where the confirmations that count are chosen.
  useEffect(() => {
    if (!goalsWanted || awards) return
    let live = true
    const soon = setTimeout(() => {
      Promise.all(goalsWanted.split(",").map(async (each) => {
        const [award, mode] = each.split(" ") as [SlotAward, Goal["mode"]]
        return [each, await backend.awardSlots(award, readQslSources(), mode)] as const
      })).then((lists) => {
        if (!live) return
        // What spots now say about goals is not news about the spots.
        quietUntil.current = Math.max(quietUntil.current, Date.now() + 500)
        setGoalLists(Object.fromEntries(lists))
      }, (e) => live && setStatus(String(e)))
    }, 700)
    return () => { live = false; clearTimeout(soon) }
  }, [backend, goalsWanted, awards, rows])
  const tracked = useMemo(
    () => goals.flatMap((goal) => (goal.paused || !goalLists[listOf(goal)] ? [] : [{ goal, progress: progressOf(goal, goalLists[listOf(goal)]) }])),
    [goals, goalLists],
  )
  // Who heard the operator, from the reports kept beside the log.
  const [reportedMe, setReportedMe] = useState<[string, string][]>([])
  const [reach, setReach] = useState<Reach>(new Map())
  useEffect(() => {
    if (!ownCall) {
      setReach(new Map())
      return setReportedMe([])
    }
    let live = true
    backend.heardMe(ownCall).then((list) => live && setReportedMe(list), () => {})
    backend.heardIn(ownCall).then((list) => live && setReach(reachOf(list)), () => {})
    return () => { live = false }
  }, [backend, ownCall, minuteNow, activity])
  // Asking is what keeps the named antenna in use.
  useEffect(() => {
    let live = true
    backend.antennaInUse().then((name) => live && setAntenna(name), () => {})
    return () => { live = false }
  }, [backend, minuteNow])
  // Who uses LoTW and the rest, by the lists in Settings.
  const [membership, setMembership] = useState<Record<string, Member>>({})
  const spottedCalls = useMemo(() => [...new Set(bus.spots.map((s) => s.call))].sort().join(" "), [bus.spots])
  useEffect(() => {
    if (!spottedCalls) return setMembership({})
    let live = true
    backend.members(spottedCalls.split(" ")).then((m) => live && setMembership(m), () => {})
    return () => { live = false }
  }, [backend, spottedCalls, drawer])
  // What decoder programs read since the window opened.
  const [session, setSession] = useState<Session>(new Map())
  const [toMe, setToMe] = useState<Decode[]>([])
  const [offPrograms, setOffPrograms] = useState<string[]>([])
  const myCalls = useMemo(() => [ownCall, ...(bus.decoders ?? []).map((d) => d.myCall)].filter(Boolean).join(" "), [ownCall, bus.decoders])
  const gaveMe = useMemo(() => reportsTo(myCalls.split(" "), toMe), [myCalls, toMe])
  useEffect(() => {
    let live = true
    let stop = () => {}
    const take = (rows: Decode[]) => {
      if (!live || !rows.length) return
      setSession((now) => hear(now, rows))
      const directed = rows.filter((d) => d.to)
      if (directed.length) setToMe((now) => [...now, ...directed].slice(-2_000))
    }
    void backend.onDecodes(take).then(async (off) => {
      if (!live) return off()
      stop = off
      take(await backend.recentDecodes())
    }).catch((e) => live && setStatus(String(e)))
    return () => {
      live = false
      stop()
    }
  }, [backend])
  // What activators announced, for a station heard without a park.
  const [plans, setPlans] = useState<PlannedPark[]>([])
  useEffect(() => {
    if (!bus.parksOn) return setPlans([])
    let live = true
    const read = () => backend.parksFeed().then((f) => live && setPlans(f.planned), () => {})
    read()
    const every = setInterval(read, 60_000)
    return () => {
      live = false
      clearInterval(every)
    }
  }, [backend, bus.parksOn])
  const listed = useMemo(() => bus.spots.map((s) => {
    const announced = s.activations.some((a) => a.reference) ? [] : plannedNow(plans, s.call, Date.now()).map((p) => p.reference)
    return membership[s.call] || announced.length ? { ...s, member: membership[s.call], ...(announced.length > 0 && { announced }) } : s
  }).map((s): SpotRow => {
    const exchange = exchangeOf(s, bus.decoders ?? [], ownCall)
    const gave = gaveMe[s.call]
    const period = bus.decoders?.find((d) => d.program === s.decode?.program)?.periodS
    return exchange || gave || period ? { ...s, ...(exchange && { exchange }), ...(gave && { gave }), ...(period && { periodS: period }) } : s
  }).filter((s) => !(s.decode && offPrograms.includes(s.decode.program) && s.sources.length === 1 && !s.exchange)), [bus.spots, bus.decoders, membership, plans, gaveMe, ownCall, offPrograms])
  // The country file's word on each call, kept after its spot has gone.
  const places = useRef(new Map<string, { entity: string | null; zone: number | null; known: boolean; dupe: boolean }>())
  for (const s of bus.spots) places.current.set(s.call, { entity: s.entity ?? null, zone: s.cqZone ?? null, known: s.known === true, dupe: s.dupe })
  const heardOwn = useMemo(() => heardBy(ownCall, reportedMe, bus.spots, Date.now()), [ownCall, reportedMe, bus.spots, minuteNow])
  const roster = useMemo(
    () => {
      const now = Date.now()
      const { rows, hidden } = applyRules(rules, listed, line.call, today(), ownCall, now, ownEntity, (s, confirmed) => goalsFor(s, tracked, confirmed), heardOwn)
      const both = judged(withReach(rows, reach), listed, ownPlace, ownCall, now).map((s) => ({ ...s, both: bothActive(s.activations, line.myRef) }))
      return { rows: both, hidden }
    },
    [rules, listed, line.call, line.myRef, ownCall, ownEntity, ownPlace, minuteNow, tracked, heardOwn, reach],
  )
  // The other apps mark the same stations on their waterfalls.
  const dialHz = bus.rig?.freqHz ?? null
  const listedRows = useRef(roster.rows)
  listedRows.current = roster.rows
  const markedDial = useRef(dialHz)
  markedDial.current = dialHz
  useEffect(() => {
    // By the clock, because on a busy band the list changes many times a second.
    let said = "[]"
    const every = setInterval(() => {
      const markers = markersOf(listedRows.current, markedDial.current)
      const text = JSON.stringify(markers)
      if (text === said) return
      said = text
      backend.setMarkers(markers).catch((e) => setStatus(String(e)))
    }, 1000)
    return () => clearInterval(every)
  }, [backend])
  const [alerts, setAlerts] = useState(() => readAlerts(localStorage))
  const changeAlerts = (next: typeof alerts) => {
    saveAlerts(localStorage, next)
    setAlerts(next)
  }
  const [notices, setNotices] = useState<Notice[]>([])
  /** Those that came since the window opened, for the panel. The newest first. */
  const [past, setPast] = useState<Notice[]>([])
  const newest = notices[0]
  useEffect(() => {
    if (newest) setPast((all) => (all.some((n) => n.id === newest.id) ? all : [newest, ...all].slice(0, 100)))
  }, [newest])
  const [lastNotice, setLastNotice] = useState<Notice | null>(null)
  const [center, setCenter] = useState<{ key: string; at: number } | null>(null)
  const fired = useRef<Fired>(new Map())
  // Until then, spots are noted without an alert: at the start, and after the
  // operator changes what counts.
  const quietUntil = useRef(Infinity)
  const [script, setScript] = useState(NO_SCRIPT)
  const bandMap = view.look === "band"
  const dialBand = bandOf(rigDial(bus)?.freqHz)
  // The band map shows one band. It starts on the radio's and follows it to a new one.
  useEffect(() => {
    if (bandMap && dialBand) setSpotBand(dialBand)
  }, [bandMap, dialBand])
  const lastBand = useRef(dialBand)
  useEffect(() => {
    if (!dialBand || dialBand === lastBand.current) return
    if (lastBand.current && view.clearOnBand) void backend.clearSpots()
    lastBand.current = dialBand
  }, [backend, dialBand, view.clearOnBand])
  const dialMode = modeGroup(rigDial(bus)?.mode ?? "")
  const [follow, setFollow] = useState(() => localStorage.getItem(SPOT_FOLLOW_KEY) === "on")
  // A lost radio leaves the list as it is.
  useEffect(() => {
    if (!follow) return
    if (dialBand) setSpotBand(dialBand)
    if (dialMode) setChoices((all) => withChoice(all, view.perBand, dialBand ?? "", { mode: dialMode }))
  }, [follow, dialBand, dialMode, view.perBand])
  const mapBand = spotBand in BANDS ? spotBand : bandOf(line.freqHz) ?? "20M"
  const chosenBand = bandMap ? mapBand : spotBand
  const { mode: spotMode, show: spotShow, feed: spotFeed } = choiceOf(choices, view.perBand, chosenBand)
  const choose = (change: Partial<Choice>) => setChoices((all) => withChoice(all, view.perBand, chosenBand, change))
  const filtered = spotMode !== "" || spotShow !== "all" || spotFeed !== "" || (!bandMap && spotBand !== "")
  const [layout, setLayoutNow] = useState(() => readLayout(localStorage))
  useEffect(() => setLayoutNow(readLayout(localStorage, spotFeed)), [spotFeed])
  const setLayout = useCallback((next: Layout) => {
    saveLayout(localStorage, next, spotFeed)
    setLayoutNow(next)
  }, [spotFeed])
  const ownGrid = info?.profile?.grid
  /** Squares as `FN31` the operator chose not to use this time. */
  const [gridKept, setGridKept] = useState<string | null>(null)
  // Another laptop or a new profile may change it too, so the profile is watched and not the buttons.
  useEffect(() => {
    if (info?.profile) noteGrid(ownGrid ?? "", bus.gpsGrid, Date.now())
  }, [info?.profile, ownGrid])
  const moved = info?.profile ? newGrid(bus.gpsGrid, ownGrid) : null
  const home = useMemo(() => (ownGrid ? parseLocator(ownGrid)?.center ?? null : null), [ownGrid])
  // The list holds still while the operator points at it, when they asked for that.
  const [pointing, setPointing] = useState(false)
  const still = useRef<typeof roster | null>(null)
  if (!view.hold || !pointing) still.current = null
  else still.current ??= roster
  const listedNow = still.current ?? roster
  const spots = useMemo(() => {
    const shown = listedNow.rows.filter(s => (!spotFeed || s.sources.includes(spotFeed)) && (!spotBand || s.band === spotBand) && (!spotMode || s.mode === spotMode || modeGroup(s.mode) === spotMode) && shows(spotShow, s) && (fieldMode !== "hunt" || huntable(s)))
    // Stepping through spots follows the order on the screen.
    return bandMap && !mapOpen ? onBand(shown, mapBand) : view.heardFirst ? heardFirst(inOrder(shown, layout.sort, home), Date.now()) : inOrder(shown, layout.sort, home)
  }, [listedNow, spotFeed, spotBand, spotMode, spotShow, fieldMode, bandMap, mapOpen, mapBand, layout.sort, home, view.heardFirst])
  // All bands with the other filters, whichever band is shown.
  const fitsMode = useCallback((mode: string) => !spotMode || mode === spotMode || modeGroup(mode) === spotMode, [spotMode])
  const barsShown = view.bars || (space.on && space.panels.some((panel) => panel.id === "bands" && panel.shown))
  const counts = useMemo(() => (barsShown ? bandCounts(listedNow.rows.filter((s) => (!spotFeed || s.sources.includes(spotFeed)) && (!spotMode || s.mode === spotMode || modeGroup(s.mode) === spotMode) && shows(spotShow, s) && (fieldMode !== "hunt" || huntable(s)))) : []), [barsShown, listedNow, spotFeed, spotMode, spotShow, fieldMode])
  const tuned = useCallback((s: RosterRow) => onRadio(s, bus.rig), [bus.rig])
  const openMenu = (e: { preventDefault(): void; clientX: number; clientY: number; currentTarget: Element }, i: number, cell: SortBy) => {
    e.preventDefault()
    if (!spots[i]) return
    selectSpot(spotKey(spots[i]))
    const box = e.currentTarget.getBoundingClientRect()
    // A key press has no pointer to go by.
    setMenu({ spot: spots[i], cell, x: e.clientX || box.left, y: e.clientY || box.bottom })
  }
  const bands = useRef(newTrack(Date.now()))
  const [mutedHints, setMutedHints] = useState(() => readMuted(localStorage))
  const hints = useMemo(() => {
    const now = Date.now()
    bands.current = followBands(bands.current, roster.rows, dialBand, now)
    return hintsFor(roster.rows, bands.current, home, mutedHints, now, units)
  }, [roster, dialBand, home, mutedHints, units])
  /** Stations passed over for a while, by call and band. */
  const [passed, setPassed] = useState<ReadonlyMap<string, number>>(new Map())
  const best = useMemo(() => nextBest(spots, passed, Date.now(), line.call.trim().toUpperCase()), [spots, passed, line.call, minuteNow])
  /** By the name of the radio, with "" for the one that the logger uses. */
  const [scans, setScans] = useState<Readonly<Record<string, Scan>>>({})
  const [scanSettings, setScanSettings] = useState(() => readScan(localStorage))
  const scanStops = useMemo(() => stops(spots, scanSettings, (s) => heardHere(s, Date.now()), bus.receivers), [spots, scanSettings, bus.receivers, minuteNow])
  const markOf = useCallback((s: RosterRow) => markFor(s, alerts), [alerts])
  const spotSel = spots.findIndex(s => spotKey(s) === selectedSpot)
  // Selects the station in the list or on the map. It never tunes or drafts.
  const showAlerted = (one: NonNullable<Notice["spot"]>) => {
    const found = spots.find((s) => s.call === one.call && s.band === one.band && s.mode === one.mode)
    if (found) selectSpot(spotKey(found))
    else setStatus(`${one.call} is not in the spots shown. It may be gone, or a filter hides it`)
  }
  const setSpotSel = (index: number) => selectSpot(spots[index] ? spotKey(spots[index]) : null)
  const [post, setPost] = useState<{ call: string; hz: number; session: number; cluster: string | null; park?: string } | null>(null)
  const [publicNote, setPublicNote] = useState("")
  const [posting, setPosting] = useState(false)
  const [postError, setPostError] = useState("")
  /** Reviewed while no cluster was connected. Each is sent only by a press. */
  const [waitingSpots, setWaitingSpots] = useState(() => readWaiting(localStorage, Date.now()))
  const [waitMinutes, setWaitMinutes] = useState<number>(USUAL_WAIT)
  const keepWaiting = (list: WaitingSpot[]) => {
    setWaitingSpots(list)
    saveWaiting(localStorage, list)
  }
  useEffect(() => {
    if (!waitingSpots.length) return
    const timer = setInterval(() => {
      const left = stillWaiting(waitingSpots, Date.now())
      // A new list also renews the minutes that are shown.
      if (left.length !== waitingSpots.length) saveWaiting(localStorage, left)
      setWaitingSpots([...left])
    }, 15_000)
    return () => clearInterval(timer)
  }, [waitingSpots])
  const sendWaiting = async (spot: WaitingSpot) => {
    if (!bus.cluster || posting || !stillWaiting([spot], Date.now()).length) return
    setPosting(true)
    try {
      await backend.postSpot(bus.clusterSession, spot.call, spot.hz, spot.note)
      keepWaiting(waitingSpots.filter((s) => s.id !== spot.id))
      setStatus(`Sent ${spot.call} to the cluster. The cluster does not confirm that it was published.`)
    } catch (e) {
      setStatus(String(e))
    } finally {
      setPosting(false)
    }
  }
  /** A contact just logged whose known park could be spotted. */
  const [parkSpot, setParkSpot] = useState<ParkSpot | null>(null)
  const spotted = useRef(new Set<string>())
  const [contactId, setContactId] = useState<number | null>(null)
  /** Contacts deleted this session, oldest first, for Ctrl+Z. */
  const [undo, setUndo] = useState<number[]>([])
  const [deletedRows, setDeletedRows] = useState<Row[]>([])
  const [aids, setAids] = useState<CallAids>(NO_AIDS)
  const [callFiles, setCallFiles] = useState<CallFiles>({ checkPartial: null, callHistory: null })
  const [scpPath, setScpPath] = useState<string | null>(() => localStorage.getItem(SCP_KEY))
  const [historyPath, setHistoryPath] = useState<string | null>(() => localStorage.getItem(HISTORY_KEY))
  const [countryPath, setCountryPath] = useState<string | null>(() => localStorage.getItem(COUNTRIES_KEY))
  const [countryFile, setCountryFile] = useState<CountryFile | null>(null)
  const aidsSeq = useRef(0)
  const [digitalMode, setDigitalMode] = useState("")
  const [messages, setMessages] = useState<Messages>(() => readMessages(localStorage))
  /** The line for a text that no key has is open. */
  const [typing, setTyping] = useState(false)
  /** This window keeps voice keying armed. */
  const [voxKept, setVoxKept] = useState(false)
  /** The last message handed to the station, for Esc to stop. */
  const lastMessage = useRef<{ id: string; at: number; key: string; radio: string } | null>(null)
  // Contest mode is off at every start, and so is the repeated CQ.
  const [contestMode, setContestMode] = useState<ContestMode>("off")
  const [repeatCq, setRepeatCq] = useState(false)
  const [cqPause, setCqPause] = useState(readCqPause)
  /** The call that got the first message of this contact. */
  const [told, setTold] = useState<string | null>(null)
  /** The message on the air that follows the call, and a change of it that waits for more typing. */
  const follower = useRef(new CallFollower())
  const correction = useRef<ReturnType<typeof setTimeout>>(undefined)
  /** The CQs that go on, the message they repeat, and where they began. */
  const cqs = useRef<{ run: CqRun; out: Outgoing; id: string; freqHz: number | null; mode: string; operator: string; radio: string } | null>(null)
  const [cqLine, setCqLine] = useState("")
  const working = useRef(false)
  const [found, setFound] = useState<FoundStation | null>(null)
  const [looking, setLooking] = useState(false)
  /** The call in the lookup window, or null while it is closed. */
  const [about, setAbout] = useState<string | null>(null)
  const [lookup, setLookup] = useState<LookupSettings | null>(null)
  /** The call on the line, for dropping an answer about another one. */
  /** What tells this operator. It stays out of reports and the log for diagnosis. */
  const known = [info?.profile?.call, info?.profile?.operator, info?.profile?.grid, info?.seat.helper, info?.seat.position]
  const knownNow = useRef(known)
  knownNow.current = known
  useEffect(() => {
    if (status) backend.noteDiagnosis(redact(status, knownNow.current)).catch(() => {})
  }, [backend, status])
  const callNow = useRef("")
  const callRef = useRef<HTMLInputElement>(null)
  const searchRef = useRef<HTMLInputElement>(null)
  /** The entry box being typed in. */
  const [inBox, setInBox] = useState<EntryField | null>(null)
  const [tiles, setTiles] = useState(() => readTiles(localStorage))
  const fieldRefs = useRef<Partial<Record<EntryField, HTMLInputElement | null>>>({})
  const checkSeq = useRef(0)

  const [logSort, setLogSort] = useState<Sort<LogColumn>>(null)
  const sortNow = useRef(logSort)
  const refresh = useMemo(
    () => historySearch<Row>((q) => backend.search(q, LOG_SHOWN, sortNow.current), setRows, setStatus),
    [backend],
  )
  useEffect(() => {
    sortNow.current = logSort
    refresh()
  }, [refresh, logSort])
  const [totals, setTotals] = useState<LogTotals | null>(null)
  // The list is new after every change of the log.
  useEffect(() => {
    let live = true
    const soon = setTimeout(() => backend.logTotals().then((t) => live && setTotals(t), () => {}), 300)
    return () => { live = false; clearTimeout(soon) }
  }, [backend, rows])

  useEffect(() => {
    setTheme(applyTheme(localStorage.getItem(THEME_KEY) ?? "system"))
    backend.info().then(setInfo, (e) => setStatus(String(e)))
    callRef.current?.focus()
    const t = setInterval(() => setClock(utcClock(new Date())), 1000)
    return () => clearInterval(t)
  }, [backend])

  // Ask the logbook about the line after every change. Older answers are dropped.
  useEffect(() => {
    const seq = ++checkSeq.current
    backend.check(line, contest).then(
      (c) => seq === checkSeq.current && setCheck(c),
      (e) => seq === checkSeq.current && setStatus(String(e)),
    )
  }, [backend, line, contest])

  // Check partial, N+1 and call history for the call as it is typed.
  useEffect(() => {
    const seq = ++aidsSeq.current
    if (line.call.trim().length < 2) return setAids(NO_AIDS)
    backend.callAids(line.call).then(
      (a) => seq === aidsSeq.current && setAids(a),
      () => seq === aidsSeq.current && setAids(NO_AIDS),
    )
  }, [backend, line.call, rows, countryFile])

  useEffect(() => {
    backend.lookupSettings().then(setLookup, (e) => setStatus(String(e)))
  }, [backend])

  // What was looked up before shows while typing. Nobody is asked for it.
  useEffect(() => {
    callNow.current = line.call
    setFound(null)
    setLooking(false)
    if (!lookup?.on.length || !looksWhole(line.call)) return
    backend.knownStation(line.call).then((f) => callNow.current === line.call && setFound((now) => now ?? f), () => {})
  }, [backend, line.call, lookup])

  const lookUp = (again: boolean) => {
    const call = line.call
    if (!lookup?.on.length || !looksWhole(call)) return
    setLooking(true)
    backend
      .lookUp(call, again)
      .then((f) => callNow.current === call && setFound(f), (e) => callNow.current === call && setStatus(String(e)))
      .finally(() => callNow.current === call && setLooking(false))
  }

  // The operator's files, read again whenever the choice changes.
  useEffect(() => {
    if (!scpPath && !historyPath) return setCallFiles({ checkPartial: null, callHistory: null })
    backend.loadCallFiles(scpPath, historyPath).then(setCallFiles, (e) => setStatus(String(e)))
  }, [backend, scpPath, historyPath])

  useEffect(() => {
    if (!countryPath) return
    backend.loadCountryFile(countryPath).then(setCountryFile, (e) => setStatus(String(e)))
  }, [backend, countryPath])

  const keepCountries = async (path: string) => {
    // Read before it is remembered, so a wrong file changes nothing.
    try {
      setCountryFile(await backend.loadCountryFile(path))
      localStorage.setItem(COUNTRIES_KEY, path)
      setCountryPath(path)
      setStatus("")
    } catch (e) {
      setStatus(String(e))
    }
  }

  const chooseCountries = async () => {
    const path = await backend.pickFile("countries")
    if (path) await keepCountries(path)
  }

  const forgetCountries = () => {
    localStorage.removeItem(COUNTRIES_KEY)
    setCountryPath(null)
    backend.loadCountryFile(null).then(setCountryFile, (e) => setStatus(String(e)))
  }

  const chooseFile = async (kind: "checkPartial" | "callHistory") => {
    const path = await backend.pickFile(kind)
    if (!path) return
    localStorage.setItem(kind === "checkPartial" ? SCP_KEY : HISTORY_KEY, path)
    if (kind === "checkPartial") setScpPath(path)
    else setHistoryPath(path)
  }

  const forgetFile = (kind: "checkPartial" | "callHistory") => {
    localStorage.removeItem(kind === "checkPartial" ? SCP_KEY : HISTORY_KEY)
    if (kind === "checkPartial") setScpPath(null)
    else setHistoryPath(null)
  }

  const suggested = expectedExchange(aids.history, contest)

  const serialBand = (bandOf(line.freqHz) ?? line.band ?? "").toUpperCase() || null
  const serialSlot = contest?.sentExchange?.includes("#") ? `${contest.id}|${score?.nextSerials ? serialBand : ""}` : null
  /** Serial numbers reserved on the shared log and not sent yet. */
  const [reserved, setReserved] = useState<Record<string, number | null>>({})
  const reservedNow = serialSlot ? reserved[serialSlot] : undefined
  const calling = line.call.trim() !== ""
  useEffect(() => {
    if (!contest || !score || !serialSlot || !calling || reservedNow !== undefined || held?.slot === serialSlot) return
    let live = true
    // The number must not change while it is sent, so a late one is not used.
    const late = new Promise<never>((_, no) => setTimeout(() => no("it did not answer in time"), 1500))
    Promise.race([backend.contestSerial(contest, serialBand), late]).then(
      (n) => live && setReserved((old) => ({ ...old, [serialSlot]: n })),
      (e) => {
        if (!live) return
        setReserved((old) => ({ ...old, [serialSlot]: null }))
        setStatus(`No serial number was reserved on the shared log: ${e}. This computer counts by itself, so another can send the same number`)
      },
    )
    return () => { live = false }
  }, [backend, contest, score === null, serialSlot, serialBand, calling, reservedNow, held?.slot])
  const serialNow = held && held.slot === serialSlot ? held.n : freeSerial(reservedNow ?? serialOn(score, serialBand), serialSlot, waiting?.serial ?? null)
  const sending = exchangeToSend(line.exchangeSent, contest, serialNow, undefined, score?.lastReceived)

  const scoreboard = useScoreboard(backend, contest, score, readCabrillo)

  /** Asked once whether spots may show again, which ends an unassisted entry. */
  const [showAgain, setShowAgain] = useState(false)
  const turnAlone = (on: boolean) => {
    if (!on && !showAgain) {
      setShowAgain(true)
      setStatus("Spots and copied calls would show again, and this entry would be assisted from now on. Press again to do it")
      return
    }
    setShowAgain(false)
    setUnassisted(turnUnassisted(localStorage, unassisted, on, Date.now()))
    setStatus(on ? "Unassisted: spots are hidden here, and calls copied from CW in FathomCW" : "Spots show again. This entry is assisted from now on")
  }
  useEffect(() => {
    backend.tellContest(contest?.id ?? "", contest ? sending.trim() : "", alone).catch((e) => setStatus(String(e)))
  }, [backend, contest, sending, alone])

  // Ask once for a burst of spots, and again after each contact.
  const spotsNow = useRef(heardBus.spots)
  spotsNow.current = heardBus.spots
  // Turning the dial sends the same spots again, which must not put it off.
  const slots = contest && !alone ? heardBus.spots.map(slotKey).join("\n") : ""
  useEffect(() => {
    if (!contest || !slots) return
    let live = true
    const timer = setTimeout(() => {
      const asked = spotsNow.current
      backend.contestSpots(contest, asked.map(askedOf)).then(
        (found) => live && setStandings(new Map(found.map((standing, i) => [slotKey(asked[i]!), standing]))),
        (e) => live && setStatus(String(e)),
      )
    }, 200)
    return () => {
      live = false
      clearTimeout(timer)
    }
  }, [backend, contest, slots, score])

  // The contest score, after each contact, whenever the setup changes, and
  // each minute so the rates stay current.
  const minute = clock.slice(0, 5)
  useEffect(() => {
    if (!contest) return setScore(null)
    let live = true
    backend.contestScore(contest).then(
      (v) => live && setScore(v),
      (e) => live && setStatus(String(e)),
    )
    return () => {
      live = false
    }
  }, [backend, contest, rows, minute])

  // Today's activation, after each contact logged from a park or summit.
  const activating = line.myRef.trim() !== ""
  useEffect(() => {
    if (!activating) return setOutings([])
    let live = true
    backend.outings().then(
      (found) => live && setOutings(found),
      (e) => live && setStatus(String(e)),
    )
    return () => {
      live = false
    }
  }, [backend, activating, rows])

  const hereGrid = bus.gpsGrid || ownGrid || ""
  useEffect(() => {
    // A square of four characters is too large to tell which park this is.
    if (!activating || hereGrid.length < 6) return setBeside([])
    let live = true
    backend.nearPlaces(hereGrid, BESIDE_KM).then(
      (v) => live && setBeside(v.rows),
      (e) => live && setStatus(String(e)),
    )
    return () => {
      live = false
    }
  }, [backend, activating, hereGrid])
  const also = maybeAlso(beside, line.myRef)

  const runContest = (setup: ContestSetup | null) => {
    saveContest(localStorage, setup)
    setContest(setup)
    setUnassisted(readUnassisted(localStorage, setup))
    setShowAgain(false)
    setConfirmDupe(false)
    setStatus(setup ? `Logging into ${setup.id}` : "Contest stopped. New contacts are logged without a contest")
  }

  useEffect(() => {
    refresh(searching ? query : "")
  }, [searching, query, refresh])

  /** After a correction, delete or restore: the table, the dupe check and the deleted list. */
  const changed = useCallback(() => {
    refresh()
    setCheck(null)
    backend.deletedContacts().then(setDeletedRows, () => {})
  }, [backend, refresh])

  const [share, setShare] = useState(() => readShare(localStorage))
  const [keyFile, setKeyFile] = useState(() => localStorage.getItem(ACTIVATION_KEY))
  const keepKeyFile = useCallback((path: string) => {
    localStorage.setItem(ACTIVATION_KEY, path)
    setKeyFile(path)
  }, [])
  const [exchange, setExchange] = useState<Exchange>({ view: null, problem: null, at: "", busy: false })
  const exchangeNow = useRef(() => {})
  useEffect(() => {
    const setup = share.on ? shareSetup(share, keyFile) : null
    if (!setup) {
      setExchange({ view: null, problem: null, at: "", busy: false })
      return
    }
    let live = true
    let busy = false
    const run = async () => {
      if (busy) return
      busy = true
      setExchange((old) => ({ ...old, busy: true }))
      const at = () => utcClock(new Date())
      try {
        const view = await backend.shareLog(setup)
        if (!live) return
        setExchange({ view, problem: null, at: at(), busy: false })
        if (view.added + view.updated > 0) changed()
      } catch (e) {
        if (live) setExchange((old) => ({ ...old, problem: String(e), busy: false }))
      } finally {
        busy = false
      }
    }
    exchangeNow.current = run
    // Typing a name does not leave a file for each letter.
    const soon = setTimeout(run, 1000)
    const timer = setInterval(run, SHARE_EVERY * 1000)
    return () => {
      live = false
      clearTimeout(soon)
      clearInterval(timer)
      exchangeNow.current = () => {}
    }
  }, [backend, share, keyFile, changed])

  const [live, setLive] = useState<LiveStand>({ view: null, problem: null })
  const liveNow = useRef(() => {})
  /** Starts and stops one after the other, however long each takes. */
  const liveTurn = useRef<Promise<unknown>>(Promise.resolve())
  // A search must not restart the sharing.
  const tellChanged = useRef(changed)
  useEffect(() => {
    tellChanged.current = changed
  }, [changed])
  // Joining brings a key of its own, which must not start the join again.
  const liveKey = keyComes(share) ? null : keyFile
  useEffect(() => {
    const setup = liveSetup(share, liveKey)
    setLive({ view: null, problem: null })
    if (!setup) return
    let on = true
    let changes = 0
    const look = async () => {
      try {
        const view = await backend.liveView()
        if (!on || !view) return
        setLive({ view, problem: null })
        if (view.keyFile) keepKeyFile(view.keyFile)
        if (view.changes !== changes) {
          changes = view.changes
          tellChanged.current()
        }
      } catch (e) {
        if (on) setLive((old) => ({ ...old, problem: String(e) }))
      }
    }
    let timer: ReturnType<typeof setInterval> | undefined
    const started = liveTurn.current.then(() => backend.liveStart(setup))
    liveTurn.current = started.catch(() => {})
    started.then(
      () => {
        if (!on) return
        void look()
        timer = setInterval(look, LIVE_EVERY * 1000)
        liveNow.current = look
        exchangeNow.current = () => void backend.liveNudge()
      },
      (e) => on && setLive({ view: null, problem: String(e) }),
    )
    return () => {
      on = false
      clearInterval(timer)
      liveNow.current = () => {}
      exchangeNow.current = () => {}
      liveTurn.current = liveTurn.current.then(() => backend.liveStop()).catch(() => {})
    }
  }, [backend, share, liveKey, keepKeyFile])
  // A contact just logged is only here. Say so at once instead of at the next turn.
  useEffect(() => {
    const soon = setTimeout(() => exchangeNow.current(), 500)
    return () => clearTimeout(soon)
  }, [rows])

  const byFolder = share.way === "folder"
  const badge = byFolder ? shareBadge(share.on, exchange.view, exchange.problem) : liveBadge(share.on, live.view, live.problem)
  const badgeBad = byFolder ? exchange.problem !== null : /^not|asks? to/.test(badge)

  const [files, setFiles] = useState<FilesView | null>(null)
  const [filesOpen, setFilesOpen] = useState(false)
  const [programsOpen, setProgramsOpen] = useState(false)
  const [voiceOpen, setVoiceOpen] = useState(false)
  const [voice, setVoice] = useVoice(backend, voiceOpen)
  /** Keep what was just heard, with a contact when there is one. */
  const keepHeard = (seconds: number, contact: Row | null) =>
    backend.keepClip(seconds, { freqHz: line.freqHz, mode: contact?.mode ?? line.mode, call: contact?.call ?? line.call, contact: contact?.id ?? null }).then(
      (clip) => !contact && setStatus(`Kept ${Math.round(clip.seconds)} s${clip.call ? ` of ${clip.call}` : ""}`),
      (e) => setStatus(`The sound was not kept. ${String(e)}`),
    )
  const showFiles = useCallback((view: FilesView | null) => {
    if (!view) return
    setFiles(view)
    if (view.said) setStatus(view.said)
  }, [])
  /** Do something with the log files, then show the log as it is now. */
  const withFiles = (work: Promise<FilesView | null>) => work.then((view) => {
    showFiles(view)
    if (view?.said) changed()
  }, async (e) => {
    setStatus(String(e))
    showFiles({ ...await backend.logFiles(), said: "" })
  }).catch((e) => setStatus(String(e)))
  const readFiles = useRef((_: "start" | "connect" | "change") => {})
  readFiles.current = (moment) => {
    backend.readLogFiles(moment).then((view) => {
      showFiles(view)
      if (view?.said) changed()
    }, (e) => setStatus(String(e)))
  }
  useEffect(() => {
    // The buttons in the top bar need the list before anything is loaded.
    backend.logFiles().then((view) => {
      setFiles(view)
      readFiles.current("start")
    }, (e) => setStatus(String(e)))
    const timer = setInterval(() => readFiles.current("change"), 10_000)
    return () => clearInterval(timer)
  }, [backend])
  const peersBefore = useRef<string[]>([])
  useEffect(() => {
    if (joined(peersBefore.current, bus.peers)) readFiles.current("connect")
    peersBefore.current = bus.peers
  }, [bus.peers])
  /** A contact is saved whatever happens to its backup, but the operator must know. */
  const tellBackup = useCallback(() => {
    backend.backupProblem().then((problem) => { if (problem) setStatus((said) => `${said}. ${problem}`) }, () => {})
  }, [backend])

  const restore = useCallback(
    async (id: number) => {
      try {
        const row = await backend.restoreContact(id)
        setUndo((u) => u.filter((x) => x !== id))
        setStatus(restoredNote(row))
      } catch (e) {
        setStatus(String(e))
      }
      changed()
    },
    [backend, changed],
  )

  // As text, so a new watch does not count the log again.
  const hunts = JSON.stringify([logHunt(rules.hunt), ownHunts(rules)])
  // Awards decides which confirmations count, so ask again when it closes.
  useEffect(() => {
    if (awards) return
    quietUntil.current = Infinity
    let live = true
    backend.setCounted(readCounted(localStorage))
      .catch((e) => setStatus(String(e)))
      .then(() => {
        const [hunt, own] = JSON.parse(hunts) as [Hunt, OwnHunt[]]
        return backend.setHunt(hunt, own, readQslSources())
      })
      // What is wanted in the log depends on both.
      .then(() => { if (live) return refresh() })
      .catch((e) => setStatus(String(e)))
      // The list with the new marks may arrive just after the answer.
      .finally(() => { if (live) quietUntil.current = Date.now() + 1000 })
    return () => { live = false }
  }, [backend, hunts, awards, refresh])

  useEffect(() => {
    const now = Date.now()
    const due = newAlerts(roster.rows, alerts, fired.current, now, dialBand ? { band: dialBand, mode: dialMode } : null)
      .filter((a) => a.call !== line.call.trim().toUpperCase())
    if (!due.length || now < quietUntil.current) return
    const notice = { id: now, at: utcClock(new Date(now)), text: alertText(due, alerts.words), spot: { call: due[0].call, band: due[0].band, mode: due[0].mode } }
    setNotices((shown) => [notice, ...shown].slice(0, 3))
    setLastNotice(notice)
    const first = alerts.center && mapShown && roster.rows.find((s) => s.call === due[0].call && s.band === due[0].band)
    if (first) {
      selectSpot(spotKey(first))
      setCenter({ key: spotKey(first), at: now })
    }
    // Each band and mode has its own say. The most important that wants a sound makes it.
    const wants = (how: "sound" | "speak") => due.filter((a) => choiceFor(alerts, a.band, a.mode, a.sources)[how])
    const [loud] = wants("sound")
    if (loud) {
      playAlert(loud.kind, alerts.volume, alerts.tones[loud.kind])
        .then((played) => { if (!played) setStatus("The system did not play the alert sound") })
        .catch((e) => setStatus(String(e)))
    }
    // The shell leaves out a phone that is off or may not have the feed.
    backend.alertPhones(notice.text, phoneLines(due, alerts.words)).catch((e) => setStatus(String(e)))
    const scripted = forScript(due, script)
    if (scripted.length) backend.runScript(rosterFor(roster.rows, scripted, new Date(now)), false).catch((e) => setStatus(String(e)))
    const spoken = wants("speak")
    if (spoken.length && !speakAlert(spokenText(spoken, alerts.words, alerts.speech.spelling), alerts.speech)) setStatus("This computer has no speech voice for alerts")
  }, [backend, script, roster, alerts, line.call, dialBand, dialMode, mapShown])

  useEffect(() => {
    const devices = navigator.mediaDevices
    if (!alerts.on || !devices?.enumerateDevices) return
    let before: string[] | null = null
    let live = true
    const look = () => devices.enumerateDevices().then((all) => {
      if (!live) return
      const now = all.filter((d) => d.kind === "audiooutput").map((d) => d.label)
      const text = before && outputsChanged(before, now, alerts.output)
      before = now
      if (text) setNotices((shown) => [{ id: Date.now(), at: utcClock(new Date()), text }, ...shown].slice(0, 3))
    }, () => {})
    void look()
    devices.addEventListener("devicechange", look)
    return () => { live = false; devices.removeEventListener("devicechange", look) }
  }, [alerts.on, alerts.output])

  const onScript = (what: Parameters<Parameters<typeof AlertsPanel>[0]["onScript"]>[0]) => {
    const show = (work: Promise<ScriptView>) => work.then(setScript, (e) => setStatus(String(e)))
    if (what === "choose") void show(backend.chooseScript())
    else if (what === "forget") void show(backend.forgetScript())
    else if (what === "test") {
      backend.runScript(rosterFor(roster.rows, [], new Date(), true), true).catch((e) => setStatus(String(e)))
      setTimeout(() => void show(backend.scriptStatus()), 1000)
    } else void show(backend.setScript(what.on, what))
  }
  useEffect(() => {
    // The panel shows the latest runs.
    if (rulesOpen === null || rulesOpen === "alerts") backend.scriptStatus().then(setScript, (e) => setStatus(String(e)))
  }, [backend, rulesOpen])
  useEffect(() => muteSounds(alerts.mute), [alerts.mute])
  useEffect(() => playOn(alerts.output ? { play: (data) => backend.playSound(alerts.output, data), quiet: backend.quietSounds } : null), [backend, alerts.output])
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.altKey || e.ctrlKey || e.metaKey || e.repeat || e.code !== "KeyN") return
      e.preventDefault()
      changeAlerts({ ...alerts, mute: !alerts.mute })
      setStatus(alerts.mute ? "Sound is on again" : "All sound is muted")
    }
    window.addEventListener("keydown", onKey)
    return () => window.removeEventListener("keydown", onKey)
  }, [alerts])
  // The switch works anywhere, also while a dialog is open.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.altKey || e.ctrlKey || e.metaKey || e.repeat || e.code !== "KeyS" || !script.path) return
      e.preventDefault()
      backend.setScript(!script.on, script).then((next) => {
        setScript(next)
        setStatus(next.on ? "The alert script is on" : "The alert script is off")
      }, (problem) => setStatus(String(problem)))
    }
    window.addEventListener("keydown", onKey)
    return () => window.removeEventListener("keydown", onKey)
  }, [backend, script])

  // Alerts for the band just left are out of date. Losing the dial is not a
  // band change.
  const alertBand = useRef(dialBand)
  useEffect(() => {
    if (!dialBand || dialBand === alertBand.current) return
    if (alertBand.current) setNotices([])
    alertBand.current = dialBand
  }, [dialBand])

  useEffect(() => {
    if (drawer) backend.deletedContacts().then(setDeletedRows, (e) => setStatus(String(e)))
  }, [drawer, backend])

  // The station bus: peers, the radio's dial, spots, and contacts from other apps.
  useEffect(() => {
    let live = true
    const stops: (() => void)[] = []
    // Subscribe before restoring the feed. A late snapshot must never
    // replace a newer event, including the first spots after startup.
    let version = 0
    backend.onBus(v => {
      version++
      if (live) setBus(v)
    }).then(async stop => {
      if (!live) return stop()
      stops.push(stop)
      if (localStorage.getItem(KEEP_HEARD_KEY) === "on") await backend.setHistory(true)
      if (localStorage.getItem(BUS_SPOTS_KEY) === "on") await backend.setBusSpots(true)
      if (localStorage.getItem(PARKS_KEY) === "on") await backend.setParks(true)
      if (localStorage.getItem(FLORA_KEY) === "on") await backend.setFlora(true)
      const requested = version
      const view = await backend.busView()
      if (live && requested === version) setBus(view)
    }).catch(error => live && setStatus(String(error)))
    backend
      .onLogged((said) => {
        if (!live) return
        setStatus(said)
        tellBackup()
        refresh()
      })
      .then((stop) => (live ? stops.push(stop) : stop()))
    return () => {
      live = false
      stops.forEach((stop) => stop())
    }
  }, [backend, refresh, tellBackup])

  const [offline, setOffline] = useState(false)
  useEffect(() => {
    let live = true
    let stop = () => {}
    backend.onOffline((off) => live && setOffline(off)).then(async (end) => {
      if (!live) return end()
      stop = end
      const off = await backend.isOffline()
      if (live) setOffline(off)
    }).catch((e) => live && setStatus(String(e)))
    return () => { live = false; stop() }
  }, [backend])

  useEffect(() => {
    let live = true
    let stop = () => {}
    backend.onUpdates((view) => live && view.newer && setStatus(`Version ${view.newer.version} is available. See Settings, under System`))
      .then((end) => (live ? (stop = end) : end()), () => {})
    return () => { live = false; stop() }
  }, [backend])

  const [reception, setReception] = useState(() => localStorage.getItem(RECEPTION_KEY) ?? "")
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.altKey || e.ctrlKey || e.metaKey || e.repeat || e.code !== "KeyO") return
      e.preventDefault()
      // Going online again sends what waits, so that is not left to a key.
      if (offline) openSettings("system")
      else backend.setOffline(true).then(() => setStatus("Offline. Go online again in Settings, under System"), (error) => setStatus(String(error)))
    }
    window.addEventListener("keydown", onKey)
    return () => window.removeEventListener("keydown", onKey)
  }, [backend, offline])
  useEffect(() => {
    if (!reception || offline) return
    // A failure is not worth a notice: the next one asks again, and Activity shows it when pressed.
    const ask = () => {
      for (const side of ["by", "of"] as const) backend.fetchReception(reception, side).catch(() => {})
    }
    ask()
    const every = setInterval(ask, RECEPTION_EVERY_MS)
    return () => clearInterval(every)
  }, [backend, reception, offline])

  // With a radio open, frequency and mode come from it, not the entry line.
  // Through a satellite that reading may be the downlink, so it stays out.
  const satellite = line.satellite !== undefined
  const dial = capture || satellite ? null : rigDial(bus)
  const dialKey = dial ? `${dial.freqHz} ${dial.mode}` : ""
  useEffect(() => {
    if (!dial) return
    setConfirmDupe(false)
    setFreqText(formatFrequency(dial.freqHz))
    const now = lineMode(dial, askedTune.current)
    // In a contest the operator stays in RTTY while turning the dial, though the radio only says that it sends data.
    const mode = contest && isDataMode(now) && messageKindFor(line.mode) === "digital" ? line.mode : now
    setLine((old) => (old.freqHz === dial.freqHz && old.mode === mode ? old : { ...changeMode(old, mode), freqHz: dial.freqHz }))
  }, [dialKey])

  useEffect(() => {
    if (spotSel < 0) selectSpot(null)
    if (post && post.session !== bus.clusterSession) setPost(null)
  }, [spotSel, post, bus.clusterSession])

  /** True when the spot is now in the entry line. */
  const draftSpot = (spot: SpotRow, over = line, held = capture) => {
    // The entry line has to be in view, also when it is still in use.
    setSpotsOnly(false)
    const draft = spotDraft(over, spot)
    if (!draft || held) {
      setStatus("Save or clear the current entry before drafting a spot")
      return false
    }
    setMapOpen(false)
    setUseGrid(false)
    setCapture(spot)
    setLine(draft)
    setFreqText(formatFrequency(draft.freqHz))
    setConfirmDupe(false)
    setClearArmed(false)
    setStatus(draft.mode ? "Review the spot before logging. The radio has not moved." : "Enter the mode before logging this spot")
    callRef.current?.focus()
    return true
  }

  const putAway = (id: string) => void backend.livePutAway(id).then(() => liveNow.current(), (e) => setStatus(String(e)))
  const dropDraft = (id: string) => backend.dropDraft(id).catch((e) => setStatus(String(e)))
  const openDraft = (draft: DraftRow, over = line, held = capture) => {
    if (!draftSpot(draft.spot, over, held)) return
    if (draft.exchangeRcvd || draft.exchangeSent) setLine((old) => ({ ...old, exchangeRcvd: draft.exchangeRcvd ?? "", exchangeSent: draft.exchangeSent ?? "" }))
    setStatus(`${draft.spot.call} from ${draft.spot.reporter}. Review it before logging. The radio has not moved.`)
    dropDraft(draft.id)
  }
  // A contact picked in another app opens at once on an empty line. Otherwise it waits.
  const seenDrafts = useRef(new Set<string>())
  useEffect(() => {
    const [first] = newDrafts(bus.drafts, seenDrafts.current)
    if (!first) return
    const working = contestMode !== "off"
    // Clicked there, typed on here.
    if (working) void backend.comeForward().catch(() => {})
    const call = line.call.trim().toUpperCase()
    if (call && call === first.spot.call.trim().toUpperCase()) {
      // The station is already here, and this may say more about it.
      dropDraft(first.id)
      if (!first.exchangeRcvd && !first.exchangeSent) return
      setLine((old) => ({ ...old, exchangeRcvd: first.exchangeRcvd || old.exchangeRcvd, exchangeSent: old.exchangeSent || (first.exchangeSent ?? "") }))
      setConfirmDupe(false)
      setStatus(`${first.spot.reporter} sent the exchange of ${call}. Check it before logging`)
      fieldRefs.current.exchangeRcvd?.focus()
    } else if (!capture && spotDraft(line, first.spot)) openDraft(first)
    // In a contest a call that got no answer yet gives way to the next one.
    else if (working && told === null && !line.exchangeRcvd.trim()) openDraft(first, nextLine(line), null)
    else setStatus(`${first.spot.reporter} sent ${first.spot.call}. It is below the entry line.`)
  }, [bus.drafts])

  // What another app picked. Only what comes after the window opened counts.
  const [followPicks, setFollowPicks] = useState(() => localStorage.getItem(PICK_FOLLOW_KEY) === "on")
  const pickedAt = useRef(Date.now())
  const lastPicked = useRef("")
  useEffect(() => {
    const picked = bus.picked
    if (!picked || picked.atMs <= pickedAt.current) return
    pickedAt.current = picked.atMs
    // An unassisted entry takes no help from what another app shows.
    if (!followPicks || alone || capture || cqs.current) return
    const call = followPick(line, picked, lastPicked.current)
    if (!call) return
    lastPicked.current = call
    setUseGrid(false)
    setLine((old) => ({ ...old, call }))
    setConfirmDupe(false)
    setStatus(`${call} was picked in ${PEERS.find((p) => p.id === picked.app)?.label ?? picked.app}. The radio has not moved.`)
  }, [bus.picked])
  /** Tell the other apps. Nobody has to listen. */
  const sayPicked = (spot: SpotRow) => void backend.stationPicked(spot.call, spot.grid ?? "", spot.freqHz).catch(() => {})

  /** Put the spot's station into a decoder program. Its next report shows whether it took it. */
  const fillAt = (spot: SpotRow, program: string) => {
    filling.current = { program, call: spot.call }
    backend.fillDecoder(program, spot.call, spot.grid ?? "").then(
      () => {
        setStatus(`Asked ${program} to fill in ${spot.call}${spot.grid ? "" : ". The spot has no grid, so check the one it shows"}. Start it there`)
        setTimeout(() => {
          const asked = filling.current
          if (asked?.program !== program || asked.call !== spot.call) return
          filling.current = null
          setStatus(`${program} did not take ${spot.call}. Let it accept UDP requests in its settings`)
        }, 4_000)
      },
      (e) => {
        filling.current = null
        setStatus(String(e))
      },
    )
  }
  const filling = useRef<{ program: string; call: string } | null>(null)
  useEffect(() => {
    const asked = filling.current
    if (!asked || !bus.decoders?.some((d) => d.program === asked.program && d.dxCall === asked.call)) return
    filling.current = null
    setStatus(`${asked.program} is set to call ${asked.call}. Start it there`)
  }, [bus.decoders])
  /** Why the entry line must not change now, or empty. */
  const heldBack = capture ? "Log or clear the contact in the entry line first" : satellite ? "Turn Satellite off first" : ""
  const picked = spots[spotSel]
  const goes = picked ? destinationText(destinationOf(picked, bus, heldBack), picked) : ""

  /** The spot the radio was last asked to tune to. */
  const askedTune = useRef<Asked | null>(null)
  const qsyTo = async (spot: SpotRow, tuneOnly = false) => {
    if (capture) {
      setStatus("Release the held frequency or finish this contact before tuning")
      return
    }
    if (satellite) {
      setStatus("Turn Satellite off before tuning to a spot")
      return
    }
    sayPicked(spot)
    const way = destinationOf(spot, bus)
    // The decoder programs listen to the logger's own radio.
    if (way.to === "decoder" && !tuneOnly && !radio) {
      // That program logs the contact itself, so the entry line stays as it is.
      fillAt(spot, way.program)
      return
    }
    const target = radioTarget(spot)
    const asked: Asked = { call: spot.call, mode: spot.mode, from: rigDial(bus)?.freqHz ?? null, to: target.freqHz, at: Date.now() }
    const how = !radio ? await backend.qsy(spot, target) : (await backend.tuneOther(radio, spot, target)) ? "sent" : "copied"
    // Another program is told the spot's own frequency.
    askedTune.current = how === "sent" ? asked : null
    // Another station: it has heard nothing yet.
    setTold(null)
    setLine((old) => ({
      ...old,
      call: spot.call,
      ...(how === "copied" ? { freqHz: spot.freqHz, mode: spot.mode || old.mode } : {}),
    }))
    if (how === "copied") setFreqText(formatFrequency(spot.freqHz))
    setConfirmDupe(false)
    setStatus(
      how === "sent"
        ? `Asked the radio to tune to ${spot.call} on ${spot.mhz}`
        : how === "program"
          ? `Asked ${bus.holder?.name ?? "the other program"} to tune to ${spot.call} on ${spot.mhz}`
        : `No radio to tune. Copied ${spot.call} on ${spot.mhz} into the entry line`,
    )
    focusCall()
  }

  /** Why a scan cannot run on this radio now, or empty. */
  const scanStop = (radio: string): string => {
    if (alone) return "this entry is unassisted"
    if (radio) {
      const other = ownBus.radios?.find((r) => r.name === radio)
      return !other ? "its station is not running" : !other.answers ? "the radio is not responding" : other.transmits ? "it transmits" : other.follows ? `it follows ${other.follows}` : ""
    }
    const armed = ownBus.decoders?.find((d) => d.transmitting || d.txEnabled)
    return !ownBus.connected || !ownBus.owner ? "no radio is open at the station"
      : satellite ? "Satellite is on"
      : armed ? `${armed.program} is set to transmit`
      : ownBus.voice && ownBus.voice.vox !== "off" ? "the voice sender is set to transmit"
      : cqs.current || ownBus.message?.phase === "sending" || ownBus.voice?.sending ? "something transmits"
      : ""
  }
  /** The scans as they are now, also between two drawings of the page. */
  const scansNow = useRef(scans)
  const setScan = (radio: string, scan: Scan | null) => {
    const { [radio]: _, ...rest } = scansNow.current
    scansNow.current = scan ? { ...rest, [radio]: scan } : rest
    setScans(scansNow.current)
  }
  const scanSeen = (scanned: string): Seen => {
    const other = ownBus.radios?.find((r) => r.name === scanned)
    return {
      now: Date.now(), rows: spots, stops: scanStops, stop: scanStop(scanned),
      dial: !scanned ? rigDial(ownBus) : other?.answers ? { freqHz: other.freqHz } : null,
      // A line belongs to its radio, also while it waits.
      entry: scanned === radio ? hasEntry(line) || !!capture : !!waiting && (scanned || "") === (radio ? "" : second) && hasEntry(waiting.line),
      others: Object.entries(scansNow.current).flatMap(([name, scan]) => (name === scanned ? [] : [scan])),
    }
  }
  const endScan = (radio: string, why: string) => {
    if (!scansNow.current[radio]) return
    setScan(radio, null)
    setStatus(`The scan${radio && ` on ${radio}`} ended: ${why}`)
  }
  const takeStep = (radio: string, next: Step) => {
    const before = scansNow.current[radio]
    if ("end" in next) return before ? endScan(radio, next.end) : setStatus(`No scan: ${next.end}`)
    if (next.scan !== before) setScan(radio, next.scan)
    if (next.scan.found && next.scan.found !== before?.found) {
      const found = spots.find((s) => s.call === next.scan.found && s.band === next.scan.at.band)
      if (found) selectSpot(spotKey(found))
      setStatus(`Heard ${next.scan.found}${radio && ` on ${radio}`}. The scan waits`)
    }
    if (!next.tune) return
    const target = radioTarget(next.tune)
    const asked = radio ? backend.tuneOther(radio, next.tune, target) : backend.qsy(next.tune, target).then((how) => how === "sent")
    asked.then((taken) => taken || endScan(radio, "the station did not take the frequency"), (e) => endScan(radio, String(e)))
  }
  const scanNow = useRef(() => {})
  scanNow.current = () => {
    for (const [radio, scan] of Object.entries(scansNow.current)) takeStep(radio, stepScan(scan, scanSettings, scanSeen(radio)))
  }
  // Who stops the station wants nothing to move or send by itself. Only what comes after the window opened counts.
  const stoppedAt = useRef(Date.now())
  useEffect(() => {
    const stopped = bus.stopped
    if (!stopped || stopped.atMs <= stoppedAt.current) return
    stoppedAt.current = stopped.atMs
    endCqs()
    for (const radio of Object.keys(scansNow.current)) setScan(radio, null)
    setStatus(`${stopped.by} stopped the station. Nothing scans or calls CQ now, and allow transmitting again on the Station page`)
  }, [bus.stopped])
  const scanning = Object.keys(scans).length > 0
  useEffect(() => {
    if (!scanning) return
    const every = setInterval(() => scanNow.current(), 500)
    return () => clearInterval(every)
  }, [scanning])

  const actOn = (spot: RosterRow, action: SpotAction) => {
    // A rule belongs with the ones that decide about this spot.
    const at = ownFor(rules, spot)
    const changeRules = (change: <R extends RuleSet>(rules: R) => R, said: string) => {
      const next = rules.own[at] ? { ...rules, own: rules.own.map((o, i) => (i === at ? { ...o, rules: change(o.rules) } : o)) } : change(rules)
      quietUntil.current = Math.max(quietUntil.current, Date.now() + 500)
      saveRules(localStorage, next)
      setRules(next)
      setStatus(said)
    }
    switch (action.kind) {
      case "draft": if (draftSpot(spot)) sayPicked(spot); return
      case "correct": draftSpot({ ...spot, call: action.call, maybe: null, comment: "" }); return
      case "tune": qsyTo(spot, true).catch((e) => setStatus(String(e))); return
      case "lookup":
        sayPicked({ ...spot, call: action.call })
        setAbout(action.call)
        return
      case "fill": fillAt(spot, action.program); return
      case "pass":
        backend.livePass(action.to, toPass(spot)).then(
          () => setStatus(`Passing ${spot.call} to ${action.name}, who decides about it`),
          (e) => setStatus(`Not passed: ${e}`),
        )
        return
      case "copy":
        navigator.clipboard.writeText(action.text).then(() => setStatus(`Copied ${action.text}`), () => setStatus("The system did not allow copying"))
        return
      case "log":
        setSpotsOnly(false)
        setMapOpen(false)
        setSearching(true)
        setQuery(action.query)
        return
      case "watch": changeRules((r) => addWatch(r, action.field, action.text), `Watching for ${action.text}. Rules… lists what you watch`); return
      case "ignore": changeRules((r) => addIgnore(r, action.ignore), `Ignoring ${action.ignore.text}. Rules… lists what you ignore`); return
      case "map":
        setSpotsOnly(false)
        showMap(true)
        if (!spot.grid && !placeGrid(spot) && !spot.logGrid && !spot.lookupGrid) setStatus(`${spot.call} gave no grid, so it is in the map's list but not on the map`)
        return
      case "aim":
        backend.pointAntenna(spot.call, action.azimuth, action.longPath).then(
          () => setStatus(`Asked the station to point to ${action.azimuth}° for ${spot.call}. Whoever runs the rotator decides`),
          (e) => setStatus(String(e)),
        )
        return
      case "flash": setFlash(action.entity)
    }
  }
  useEffect(() => {
    if (!flash) return
    const end = setTimeout(() => setFlash(""), 3000)
    return () => clearTimeout(end)
  }, [flash])
  useEffect(() => {
    backend.setOnTop(view.onTop).catch((e) => setStatus(String(e)))
  }, [backend, view.onTop])

  const kindNow = backend.practice ? "cw" : messageKindFor(line.mode)
  /** What a function key would send now, or null after saying why not. `change` alters the text first. */
  const compose = async (key: string, change: (text: string) => string = (text) => text): Promise<Outgoing | null> => {
    const kind = kindNow
    if (!kind) {
      setStatus(["FT8", "FT4"].includes(line.mode.trim().toUpperCase()) ? `${line.mode} messages are sent from FathomDigital's window` : isDataMode(line.mode) ? `${line.mode} is the radio's setting. Enter the mode you send, such as RTTY` : `No function-key messages for ${line.mode || "this mode"}`)
      return null
    }
    const set = backend.practice ? practiceMessages(messages, line.mode) : messages[kind]
    const message = keysOf(set, contestMode).find((k) => k.key === key)
    if (!message || !message.text.trim()) {
      setStatus(`${key} has no ${KIND_NAMES[kind]} message`)
      return null
    }
    const template = change(message.text)
    const values = (call: string) => ({ myCall: info?.profile?.call ?? "", call, rst: line.rstSent, exch: sending })
    const fill = (call: string) => fillMessage(template, values(call), set.cut)
    let filled: Filled
    if (kind === "voice") {
      const own = await backend.voiceMessages(operator).catch(() => [])
      const spoken = fillVoice(template, values(line.call), own.map((m) => m.name), (name) => recordingFor(name, operator, own))
      filled = "parts" in spoken && spoken.parts > 1 && !radio && ownBus.voice && !ownBus.voice.takesParts
        ? { problem: "The voice sender is too old to join recordings. Update Fathom Station" }
        : spoken
    } else filled = fill(line.call)
    if ("problem" in filled) {
      setStatus(`${key}: ${filled.problem}`)
      return null
    }
    return { key, kind, text: filled.text, label: `${key} ${message.label}`, wpm: kind === "cw" ? set.wpm : null, ...(kind === "digital" && { mode: sentMode(line.mode) }), ...(kind === "cw" && set.follow && { fill }) }
  }

  /** Hand a message to the station. Its id, or null after saying why it did not go. */
  const transmit = async (out: Outgoing, before = "", to = radio): Promise<string | null> => {
    const scan = scansNow.current[to]
    if (scan) {
      endScan(to, "a message is sent")
      if (scan.phase === "going") {
        setStatus("The scan was changing the frequency, so nothing was sent. Check the frequency and press again")
        return null
      }
    }
    const { key } = out
    const say = (text: string) => setStatus(`${before}${text}`)
    const last = lastMessage.current
    // A digital text waits for nothing either: the sender takes one at a time, so the new press ends the last text.
    if (last && (last.radio !== to || out.kind === "digital") && !messageOver(last.id) && Date.now() - last.at < TOO_LONG_MS) {
      // One radio at a time: the press on this one ends the other.
      await backend.stopMessages(last.id).catch(() => false)
      const until = Date.now() + NEXT_RADIO_MS
      while (going(last.id) && Date.now() < until) await new Promise((wake) => setTimeout(wake, 25))
      if (going(last.id)) {
        say(`${radioName(last.radio)} still sends, so ${key} was not sent`)
        return null
      }
    }
    try {
      const sent = await backend.sendMessage(out.kind, out.text, out.label, out.wpm, to, out.mode)
      if (sent.kind === "sent") {
        lastMessage.current = { id: sent.requestId, at: Date.now(), key, radio: to }
        clearTimeout(correction.current)
        if (out.fill) follower.current.start(sent.requestId, to, line.call, out.text, out.fill)
        else follower.current.stop()
        if (out.kind === "digital") setTimeout(() => {
          const quiet = lastMessage.current?.id === sent.requestId && messageNow.current?.requestId !== sent.requestId
          if (quiet) setStatus("FathomDigital did not answer, so nothing was sent. Press “Allow remote transmitting” there")
        }, NO_WORD_MS)
        say(`${key} to ${second === null ? "the station" : radioName(to)}: ${out.text}${out.kind === "voice" && !to && !ownBus.voice ? ". No voice sender is running here" : ""}`)
        return sent.requestId
      }
      if (sent.kind === "noStation") say(`${to ? `The station of ${to} is gone` : "Fathom Station is not running on this computer"}; ${key} was not sent`)
      else if (sent.kind === "oldStation") say(`Fathom Station is too old to send messages (it needs station API 1.7); ${key} was not sent`)
      else say(`${key}: ${sent.problem}`)
    } catch (e) {
      say(String(e))
    }
    return null
  }

  /** The app that sends said that this message ended. */
  const messageOver = (id: string) => messageNow.current?.requestId === id && messageNow.current.phase !== "sending"
  /** It said that this message is on the air, and not yet that it ended. */
  const going = (id: string) => messageNow.current?.requestId === id && messageNow.current.phase === "sending"

  /** CQs go on after message `id`, which a key press sent. */
  const keepCalling = (out: Outgoing, id: string) => {
    const run = new CqRun(cqPause)
    run.start(id, Date.now())
    cqs.current = { run, out, id, freqHz: line.freqHz, mode: line.mode, operator, radio }
  }
  /** No CQ goes out by itself any more. True when some would have. */
  const endCqs = (why = ""): boolean => {
    const on = !!cqs.current
    cqs.current?.run.stop()
    cqs.current = null
    setCqLine("")
    if (on && why) setStatus(`CQ stopped: ${why}`)
    return on
  }

  /** Send what was typed for this moment. True when it went out. */
  const sendTyped = async (template: string): Promise<boolean> => {
    if (kindNow !== "cw" && kindNow !== "digital") return false
    endCqs()
    const filled = fillMessage(template, { myCall: info?.profile?.call ?? "", call: line.call, rst: line.rstSent, exch: sending }, false)
    if ("problem" in filled) {
      setStatus(filled.problem)
      return false
    }
    return (await transmit({ key: "Text", kind: kindNow, text: filled.text, label: "Text", wpm: kindNow === "cw" ? messages.cw.wpm : null, ...(kindNow === "digital" && { mode: sentMode(line.mode) }) })) !== null
  }
  const openTyping = () => {
    if (kindNow === "cw" || kindNow === "digital") setTyping(true)
    else setStatus("A typed text goes out in CW, RTTY and PSK")
  }
  /** Morse faster or slower from the next message on. */
  const changeSpeed = (step: number) => {
    const wpm = nextSpeed(messages.cw.wpm, step)
    const next = { ...messages, cw: { ...messages.cw, wpm } }
    setMessages(next)
    saveMessages(localStorage, next)
    setStatus(`CW messages at ${wpm} wpm`)
  }

  const sendKey = async (key: string) => {
    endCqs()
    const out = await compose(key)
    if (!out) return
    const id = await transmit(out)
    if (!id || contestMode === "off") return
    if (key === "F1" && contestMode === "run" && repeatCq) keepCalling(out, id)
    // Sent by its own key, so Enter goes on from there.
    if (key === (contestMode === "run" ? "F2" : "F4") && line.call.trim()) setTold(line.call.trim())
  }

  /** One press of Enter in contest mode: the next message of the contact, and the log at its end. */
  const work = async () => {
    if (contestMode === "off" || working.current) return
    working.current = true
    try {
      const step = nextStep(contestMode, line.call, line.exchangeRcvd, told)
      if (!step.key) {
        setStatus("Type the call you hear first")
        return
      }
      // A caller is answered now, not after the rest of the CQ.
      const last = lastMessage.current
      const calling = last?.key === "F1" && !messageOver(last.id) ? last.id : null
      endCqs()
      const out = await compose(step.key, step.key === "F3" ? (text) => closing(text, line.call, told) : undefined)
      if (!out) return
      const cq = step.key === "F3" && repeatCq ? await compose("F1") : null
      if (step.log && !(await submit())) return
      if (calling) await backend.stopMessages(calling).catch(() => false)
      const id = await transmit(out, step.log ? `Logged ${line.call.trim()}. ` : "")
      if (step.log) setTold(null)
      else if (id && line.call.trim()) setTold(line.call.trim())
      if (id && step.key === "F1" && repeatCq) keepCalling(out, id)
      if (id && cq) keepCalling(cq, id)
      if (line.call.trim() && !step.log) fieldRefs.current.exchangeRcvd?.focus()
    } finally {
      working.current = false
    }
  }

  /** Stop the last message if it is recent. True when there was one to stop. */
  const stopMessage = () => {
    const calling = endCqs()
    const last = lastMessage.current
    const live = !!bus.voice && (bus.voice.sending !== "" || bus.voice.vox === "open")
    if (!live && (!last || messageOver(last.id) || Date.now() - last.at > STOP_WINDOW_MS)) {
      if (calling) setStatus("CQ stopped")
      return calling
    }
    lastMessage.current = null
    backend.stopMessages(null).then(
      (sent) => setStatus(sent ? "Stopping the message" : "Fathom Station is not connected, so the message could not be stopped from here. Stop it at the radio"),
      (e) => setStatus(String(e)),
    )
    return true
  }
  const outOfSight = spotsOnly || keys || drawer || toolsOpen || contactId !== null || correcting || qslOpen || contestOpen || qtcOpen || activity || awards || chaserOpen || outingsOpen || nearOpen || chancesOpen || antennasOpen || seatOpen || filesOpen || programsOpen || voiceOpen || rulesOpen !== null || about !== null
  /** Why no CQ may follow the last one, or null. */
  const whyNoCq = (): string | null => {
    const from = cqs.current
    if (!from) return null
    // It may go on while the operator works on the other line.
    const here = from.radio === radio
    const mode = here ? contestMode : waiting?.mode
    const at = here ? line : waiting && onDial(waiting.line, busOf(ownBus, from.radio))
    if (mode !== "run" || !at || !contest || !repeatCq) return "it was switched off"
    if (!ownBus.connected || (from.radio && !ownBus.radios?.some((r) => r.name === from.radio))) return "the station went away"
    if (at.call.trim() || (here && capture)) return "there is a call in the entry line"
    if (outOfSight) return "the entry line is out of sight"
    if (Math.abs((at.freqHz ?? 0) - (from.freqHz ?? 0)) > SAME_SPOT_HZ || at.mode !== from.mode) return "the frequency or mode changed"
    if (operator !== from.operator) return "the operator changed"
    return null
  }
  const callAgain = async () => {
    const from = cqs.current
    if (!from?.run.on || working.current) return
    const why = whyNoCq()
    if (why) return void endCqs(why)
    const next = from.run.step(ownBus.message, Date.now())
    if (next === "cq") {
      const id = await transmit(from.out, "", from.radio)
      // Stopped meanwhile: then this one must not go on either.
      if (!from.run.on) return void (id && backend.stopMessages(id).catch(() => {}))
      if (id) {
        from.id = id
        from.run.went(id, Date.now())
      } else endCqs()
      return
    }
    if (next) return void endCqs(next.ended)
    const left = from.run.left(Date.now())
    setCqLine(left === null ? "" : `CQ again in ${left} s`)
  }
  const callAgainRef = useRef(callAgain)
  callAgainRef.current = callAgain
  const calls = (contestMode === "run" || waiting?.mode === "run") && repeatCq
  useEffect(() => {
    if (!calls) return
    const every = setInterval(() => void callAgainRef.current(), 100)
    return () => {
      clearInterval(every)
      // The run ends here too, since nothing looks after it any more.
      cqs.current?.run.stop()
      cqs.current = null
      setCqLine("")
    }
  }, [calls])
  useEffect(() => {
    if (line.call.trim()) return
    setTold(null)
    setHeld(null)
  }, [line.call])
  useEffect(() => {
    if (contest) return
    setContestMode("off")
    setWaiting((other) => other && { ...other, mode: "off", told: null, serial: null })
  }, [contest])
  /** Type on the line of the other radio. This one waits as it is. */
  const changeRadio = () => {
    if (second === null || !waiting || working.current) return
    if (capture || satellite) return setStatus(capture ? "Log or clear the held contact before you change the radio" : "Switch Satellite off before you change the radio")
    // The voice sender keys the logger's own radio and must not stay open for another.
    const armed = voxKept || (bus.voice && bus.voice.vox !== "off")
    if (armed) armVox(false)
    const to = radio ? "" : second
    const next = onDial(waiting.line, busOf(ownBus, to))
    const call = line.call.trim() !== ""
    setWaiting({ line: call ? { ...line, operator: line.operator ?? operator } : line, mode: contestMode, told, serial: call && serialSlot && typeof serialNow === "number" ? { slot: serialSlot, n: serialNow } : null })
    // The number is this contact's now. The next one asks for its own.
    if (call && serialSlot) setReserved(({ [serialSlot]: _taken, ...rest }) => rest)
    askedTune.current = null
    setRadio(to)
    setLine(next)
    setFreqText(formatFrequency(next.freqHz))
    setContestMode(waiting.mode)
    setTold(waiting.told)
    setHeld(waiting.serial)
    setConfirmDupe(false)
    setClearArmed(false)
    setUseGrid(false)
    setStatus(`You are entering contacts for ${radioName(to)}${armed ? ". Voice keying was switched off" : ""}`)
    setTimeout(focusCall, 0)
  }
  // The ears of a headset with two radios follow the line and the message.
  const sender = ownBus.message?.phase === "sending" && lastMessage.current?.id === ownBus.message.requestId ? (lastMessage.current.radio ? 1 : 0)
    : ownBus.voice?.sending || ownBus.voice?.vox === "open" ? 0
    : second !== null && ownBus.radios?.some((r) => r.name === second && r.transmits) ? 1 : null
  const typed = radio ? 1 : 0
  const twoEars = !!voice?.on && voice.second !== ""
  useEffect(() => {
    if (twoEars) backend.voiceAttend(typed, sender).catch((e) => setStatus(String(e)))
  }, [backend, twoEars, typed, sender])
  const correctedRef = useRef((_: BusView["message"]) => {})
  correctedRef.current = (word) => {
    const heard = follower.current.heard(word)
    if (!heard) return
    // The next Enter goes by the call that really went out.
    if (heard.call && heard.radio === radio && told !== null) setTold(heard.call)
    setStatus(heard.why ? `The message goes on with ${heard.call || heard.text}: ${heard.why}` : `The message goes out as ${heard.text}`)
  }
  useEffect(() => correctedRef.current(ownBus.message), [ownBus.message])
  const changeRadioRef = useRef(changeRadio)
  changeRadioRef.current = changeRadio
  /** Give another radio an entry line, or take it away again. */
  const giveLine = (name: string | null) => {
    if (radio || (waiting && hasEntry(waiting.line))) return setStatus(radio ? "Change back to the first radio first" : `Log or clear the contact on ${second} first`)
    if (cqs.current?.radio) endCqs()
    setSecond(name)
    setWaiting(name === null ? null : { line: nextLine(line), mode: "off", told: null, serial: null })
  }
  /** Voice keying stays armed only while this window says so. */
  const armVox = (on: boolean, byHand = false) => {
    setVoxKept(on)
    backend.armVox(on, false, operator, byHand).catch((e) => {
      setVoxKept(false)
      setStatus(String(e))
    })
  }
  const vox = bus.voice?.vox ?? "off"
  const voxRef = useRef(vox)
  voxRef.current = vox
  // Held to talk: a key, a pedal that types one, or the button on the screen.
  const handArmed = voxKept && vox !== "off" && !!bus.voice?.byHand
  const [talkKey, setTalkKey] = useState(() => localStorage.getItem(TALK_KEY) ?? "")
  const talkHeld = useRef(false)
  const talk = useMemo(() => talker((on) => {
    talkHeld.current = on
    return backend.armVox(true, true, "", true, on)
  }, (e) => setStatus(String(e))), [backend])
  useEffect(() => {
    if (!handArmed) return
    const onKey = (e: KeyboardEvent) => {
      if (!talkKey || e.code !== talkKey) return
      e.preventDefault()
      e.stopImmediatePropagation()
      if (e.type === "keydown") talk.hold()
      else talk.release()
    }
    // A key that comes up elsewhere is never seen here.
    const away = () => talk.release()
    window.addEventListener("keydown", onKey, true)
    window.addEventListener("keyup", onKey, true)
    window.addEventListener("blur", away)
    document.addEventListener("visibilitychange", away)
    return () => {
      window.removeEventListener("keydown", onKey, true)
      window.removeEventListener("keyup", onKey, true)
      window.removeEventListener("blur", away)
      document.removeEventListener("visibilitychange", away)
      talk.release()
    }
  }, [handArmed, talk, talkKey])
  useEffect(() => {
    if (!voxKept) return
    const every = setInterval(() => {
      // Switched off elsewhere, or by itself. Only the operator arms it again.
      if (voxRef.current === "off") setVoxKept(false)
      // A held key is told more often than this already.
      else if (!talkHeld.current) backend.armVox(true, true, "").catch((e) => setStatus(String(e)))
    }, 4000)
    return () => clearInterval(every)
  }, [backend, voxKept])
  useEffect(() => hushAlerts(handArmed ? vox === "open" : voxKept || vox !== "off"), [handArmed, voxKept, vox])

  const sendKeyRef = useRef(sendKey)
  sendKeyRef.current = sendKey
  const stopMessageRef = useRef(stopMessage)
  stopMessageRef.current = stopMessage

  const focusCall = () => {
    callRef.current?.focus()
    callRef.current?.select()
  }

  const edit = (field: EntryField, value: string) => {
    if (cqs.current?.radio === radio) endCqs("you are typing")
    if (field === "call") {
      setUseGrid(false)
      clearTimeout(correction.current)
      const change = follower.current.typed(radio, line.call, normalize(field, value))
      if (change) {
        correction.current = setTimeout(() => {
          follower.current.asked(change)
          backend.changeMessage(change.id, change.text, change.radio).catch((e) => setStatus(String(e)))
        }, change.waitMs)
      }
    }
    setLine((old) => ({ ...old, [field]: normalize(field, value) }))
    setConfirmDupe(false)
    setClearArmed(false)
  }

  const offeredGrid = capture && capture !== "manual" && capture.call === line.call.trim() ? capture.grid : null
  /** Offer to spot the park just worked. Only a live contact with a park in the operator's own list. */
  const offerParkSpot = (row: { call: string; theirRef: string; mode: string }) => {
    setParkSpot(null)
    const next = bus.cluster && line.freqHz && line.startMs === undefined && !satellite ? parkSpotFor(row, line.freqHz, Date.now()) : null
    if (!next || spotted.current.has(next.key)) return
    backend.placeNames([next.reference]).then((names) => names[next.reference] && setParkSpot(next), () => {})
  }
  /** Log the line. True when it was saved. */
  const submit = async (): Promise<boolean> => {
    if (stillTuning(askedTune.current, dial, Date.now())) {
      setStatus(`The radio is still on its way to ${askedTune.current!.call}. Press Enter again when the frequency has changed`)
      return false
    }
    if (isDataMode(line.mode)) {
      setStatus(`${line.mode} is the radio's setting. Enter the mode of the contact, such as FT8`)
      document.querySelector<HTMLInputElement>("input[name=mode]")?.select()
      return false
    }
    const gap = fieldGap(fieldMode, line)
    const asked = gap ? `${line.call} ${gap.field}` : ""
    if (gap && fieldAsked.current !== asked) {
      fieldAsked.current = asked
      setStatus(`Not logged yet: ${gap.text}. Fill it in, or press Enter again to log it as it is`)
      fieldRefs.current[gap.field]?.focus()
      return false
    }
    const reviewed = useGrid && offeredGrid ? { ...line, grid: offeredGrid } : line
    const result = await backend.log({ ...reviewed, exchangeSent: sending }, confirmDupe, contest)
    if (result.kind === "saved") {
      setStatus(`Logged ${result.row.call} at ${result.row.time} on ${result.row.band} ${result.row.mode}`)
      offerParkSpot(result.row)
      if (voice?.on && voice.withContacts && messageKindFor(line.mode) === "voice") keepHeard(secondsSince(line.startMs, Date.now(), voice.minutes), result.row)
      setCapture(null)
      setClearArmed(false)
      fieldAsked.current = ""
      setLine(nextLine(line))
      setConfirmDupe(false)
      setHeld(null)
      if (serialSlot && held?.slot !== serialSlot) setReserved(({ [serialSlot]: _sent, ...rest }) => rest)
      if (alerts.logged) playLogged(alerts.volume).catch((e) => setStatus(String(e)))
      tellBackup()
      refresh()
      focusCall()
      return true
    } else if (result.kind === "dupe") {
      setConfirmDupe(true)
      setStatus(
        `Duplicate of ${result.of.call} at ${result.of.time} on ${result.of.band} ${result.of.mode}. Enter logs it anyway. Esc goes back to editing.`,
      )
    } else {
      // The contest cannot read the exchange. Enter once more logs it as typed.
      if (result.kind === "unsure") setConfirmDupe(true)
      setStatus(result.kind === "unsure" ? `Not logged yet: ${result.problem.message}. Correct it, or press Enter again to log it as typed` : result.problem.message)
      const target = fieldRefs.current[result.problem.field as EntryField]
      if (target) target.focus()
    }
    return false
  }

  const keepParked = (next: ParkedDraft[]) => {
    saveParked(localStorage, next)
    setParked(next)
  }

  /** Clear the line for the next contact, with nothing of this one left. */
  const startOver = () => {
    setCapture(null)
    setLine(nextLine(line))
    setConfirmDupe(false)
    setClearArmed(false)
  }

  /** Pin a phone contact now, also while another mode's decoder is open. */
  const pinPhone = () => {
    if (capture && capture !== "manual") {
      setStatus("Log or clear the drafted spot first")
      return
    }
    if (line.startMs !== undefined) {
      setStatus("This contact has started already. Its times are below the entry line")
      return
    }
    const radio = satellite ? null : rigDial(bus)
    const next = capturePhone(line, radio, Date.now())
    setSpotsOnly(false)
    setMapOpen(false)
    setCapture("manual")
    setLine(next)
    setFreqText(formatFrequency(next.freqHz))
    setConfirmDupe(false)
    setClearArmed(false)
    setStatus(radio && modeGroup(radio.mode) !== "Phone" ? `Phone contact started. The radio says ${radio.mode || "no mode"}, so check the mode` : "Phone contact started. Frequency and start time are kept")
    focusCall()
  }

  /** Hand the seat over. A pending entry is parked first, or dropped when asked. */
  const changeOperator = async (call: string, pending: "park" | "discard") => {
    const profile = info?.profile
    if (!profile) throw new Error("Set your callsign in Settings first")
    const drafting = !!capture || hasEntry(line)
    const next = drafting && pending === "park" ? addParked(parked, park(line, profile.operator, crypto.randomUUID(), Date.now())) : parked
    if (!next) throw new Error("Too many contacts set aside. Finish or remove one first")
    const saved = await backend.saveProfile({ ...profileFields(profile), operator: call })
    // The message on the air belongs to the last operator.
    stopMessage()
    if (voxKept || vox !== "off") armVox(false)
    setInfo(saved)
    if (drafting) {
      keepParked(next)
      startOver()
    }
    setSeatOpen(false)
    setStatus(`${operatorName(saved.profile?.operator)} is now the operator${next.length > parked.length ? ". The pending contact is parked below" : ""}`)
    setTimeout(focusCall, 0)
  }

  const openParked = (draft: ParkedDraft) => {
    if (capture || hasEntry(line)) {
      setStatus("Save or clear the current entry before opening one set aside")
      return
    }
    // The radio may have moved since, so the draft holds its own frequency.
    setCapture("manual")
    setLine(draft.line)
    setFreqText(formatFrequency(draft.line.freqHz))
    setConfirmDupe(false)
    setClearArmed(false)
    keepParked(parked.filter((d) => d.id !== draft.id))
    setStatus(`This contact is credited to ${operatorName(draft.line.operator)}`)
    focusCall()
  }

  const onEntryKey = (e: ReactKeyboardEvent<HTMLInputElement>) => {
    // Ctrl+Enter is the QSY key, handled for the whole window.
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) return
    if (e.altKey && e.key.toLowerCase() === "e") {
      e.preventDefault()
      if (suggested) edit("exchangeRcvd", suggested)
      else setStatus("No call history for this call")
      return
    }
    if ((e.key === "PageUp" || e.key === "PageDown") && kindNow === "cw") {
      e.preventDefault()
      changeSpeed(e.key === "PageUp" ? 2 : -2)
      return
    }
    if (e.key === "Enter") {
      e.preventDefault()
      if (contestMode === "off" || !contest || !kindNow) submit()
      // Held down, it must not run through the contact.
      else if (e.repeat) return
      else if (e.shiftKey) {
        endCqs()
        submit()
      } else work()
    } else if (e.key === "Escape" && !keys && !drawer) {
      e.preventDefault()
      e.stopPropagation()
      if (stopMessage()) return
      if (confirmDupe) {
        setConfirmDupe(false)
        setStatus("Not logged")
      } else if (clearArmed) {
        setCapture(null)
        setLine(nextLine(line))
        setClearArmed(false)
        setStatus("Cleared")
        focusCall()
      } else if (capture || hasEntry(line)) {
        setClearArmed(true)
        setStatus("Press Esc again to clear the line")
      }
    }
  }

  const pinPhoneRef = useRef(() => {})
  const openTypingRef = useRef(openTyping)
  openTypingRef.current = openTyping

  // Window-wide keys. Letters type into the call field unless a field has focus.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const inMap = e.target instanceof Element && e.target.closest("[data-log-map]")
      if (inMap && e.key !== "Escape" && !((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f")) return
      if (post || (drawer && typingIn(e.target) && e.key !== "Escape")) return
      if (e.key === "Escape") {
        if (keys) setKeys(false)
        else if (drawer) setDrawer(false)
        else if (searching) {
          setSearching(false)
          setQuery("")
          focusCall()
        } else if (!stopMessageRef.current()) return
        e.preventDefault()
        return
      }
      if ((MESSAGE_KEYS as readonly string[]).includes(e.key) && !e.ctrlKey && !e.metaKey && !e.altKey) {
        // Browsers give F1 and F5 meanings of their own; here they are message keys.
        e.preventDefault()
        // Nothing goes out for an entry that is out of sight.
        if (outOfSight) return
        if (!e.repeat) sendKeyRef.current(e.key)
        return
      }
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "z" && !typingIn(e.target)) {
        if (keys || drawer || toolsOpen || contactId !== null || correcting || qslOpen || about !== null) return
        const id = undoTarget(undo)
        e.preventDefault()
        if (id === null) setStatus("Nothing deleted to restore")
        else restore(id)
        return
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "o") {
        // A browser would open a file.
        e.preventDefault()
        if (keys || drawer || toolsOpen || contactId !== null || correcting || qslOpen || contestOpen || qtcOpen || activity || awards || chaserOpen || outingsOpen || nearOpen || chancesOpen || antennasOpen || sharedOpen || rulesOpen || about !== null) return
        if (info?.profile) setSeatOpen(true)
        else setStatus("Set your callsign in Settings first")
        return
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
        e.preventDefault()
        setSearching(true)
        setSpotsOnly(false)
        setTimeout(() => searchRef.current?.focus(), 0)
        return
      }
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "k") {
        e.preventDefault()
        if (!outOfSight) openTypingRef.current()
        return
      }
      if (e.altKey && !e.ctrlKey && !e.metaKey && e.key.toLowerCase() === "w" && space.on && !spotsOnly && !keys && !drawer && !rulesOpen) {
        e.preventDefault()
        const ids = walk(space)
        const at = ids.indexOf(document.activeElement?.closest<HTMLElement>("[data-panel]")?.dataset.panel as PanelId)
        const next = ids[(at + (e.shiftKey ? -1 : 1) + ids.length) % ids.length]
        if (next) document.querySelector<HTMLElement>(`[data-panel=${next}]`)?.focus()
        return
      }
      if (e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown") && !keys && !drawer && !mapOpen && !rulesOpen) {
        e.preventDefault()
        setSpotSel(moveSpot(spotSel, e.key === "ArrowDown" ? 1 : -1, spots.length))
        return
      }
      if (e.altKey && e.code === "KeyP" && !e.ctrlKey && !e.metaKey) {
        e.preventDefault()
        if (keys || drawer || toolsOpen || contactId !== null || correcting || qslOpen || contestOpen || qtcOpen || activity || awards || chaserOpen || outingsOpen || nearOpen || chancesOpen || antennasOpen || seatOpen || sharedOpen || filesOpen || programsOpen || voiceOpen || rulesOpen || about !== null) return
        if (!e.repeat) pinPhoneRef.current()
        return
      }
      if (e.altKey && e.code === "KeyR" && !e.ctrlKey && !e.metaKey && contestMode !== "off") {
        e.preventDefault()
        if (!e.repeat) setContestMode(contestMode === "run" ? "search" : "run")
        return
      }
      if (e.altKey && e.code === "KeyX" && !e.ctrlKey && !e.metaKey && second !== null) {
        e.preventDefault()
        if (!e.repeat && !outOfSight) changeRadioRef.current()
        return
      }
      if (e.altKey && e.code === "KeyQ" && !e.ctrlKey && !e.metaKey && contest?.definition?.qtc) {
        e.preventDefault()
        if (!e.repeat && !outOfSight) setQtcOpen(true)
        return
      }
      if (e.altKey && e.code === "KeyL" && !e.ctrlKey && !e.metaKey) {
        e.preventDefault()
        if (keys || drawer || toolsOpen || contactId !== null || correcting || qslOpen || contestOpen || qtcOpen || activity || awards || chaserOpen || outingsOpen || nearOpen || chancesOpen || antennasOpen || seatOpen || sharedOpen || filesOpen || programsOpen || voiceOpen || rulesOpen) return
        if (!e.repeat) setAbout((now) => now ?? callNow.current.trim().toUpperCase())
        return
      }
      if (e.altKey && e.code === "KeyF" && !e.ctrlKey && !e.metaKey) {
        e.preventDefault()
        if (keys || drawer || toolsOpen || contactId !== null || correcting || qslOpen || contestOpen || qtcOpen || activity || awards || chaserOpen || outingsOpen || nearOpen || chancesOpen || antennasOpen || seatOpen || sharedOpen || filesOpen || programsOpen || voiceOpen || rulesOpen || about !== null) return
        if (!e.repeat) setFilesOpen(true)
        return
      }
      if (e.altKey && e.code === "KeyM" && !keys && !drawer && !rulesOpen) {
        e.preventDefault()
        const row = document.querySelector('[aria-label="Spots"] [aria-selected=true], [aria-label="Spot tiles"] [aria-selected=true], [aria-label="Spots by frequency"] [aria-selected=true]')
        if (spotSel >= 0) openMenu({ preventDefault() {}, clientX: 0, clientY: 0, currentTarget: row ?? document.body }, spotSel, "call")
        else setStatus("Select a spot first with Alt+Down")
        return
      }
      if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && !keys && !drawer && !mapOpen && !rulesOpen) {
        e.preventDefault()
        const spot = spots[spotSel]
        if (spot) qsyTo(spot)
        else setStatus("Select a spot first with Alt+Down")
        return
      }
      if (e.key === "?" && !(e.target instanceof HTMLInputElement && e.target.name === "comment")) {
        e.preventDefault()
        if (keys) setKeys(false)
        else openHelp("keys")
        return
      }
      if (spotsOnly || typingIn(e.target) || e.ctrlKey || e.metaKey || e.altKey) return
      if (e.key === "s" || e.key === "S") {
        e.preventDefault()
        setDrawer(true)
      } else if (e.key.length === 1 && /[a-z0-9/]/i.test(e.key) && !keys && !drawer) {
        callRef.current?.focus()
      }
    }
    window.addEventListener("keydown", onKey)
    return () => window.removeEventListener("keydown", onKey)
  }, [keys, drawer, toolsOpen, searching, refresh, capture, mapOpen, spots, post, spotSel, undo, restore, contactId, correcting, qslOpen, contestOpen, qtcOpen, activity, awards, sharedOpen, seatOpen, rulesOpen, info, spotsOnly, filesOpen, programsOpen, voiceOpen, about, space, outOfSight, contestMode, second])

  pinPhoneRef.current = pinPhone
  const problemFor = (field: string) => check?.problems.find((p) => p.field === field)
  const dupe = check?.dupe ?? null
  const goToStep = (place: StepPlace) => {
    setRulesOpen(null)
    if (place === "files") return setFilesOpen(true)
    openSettings(({ Station: "station", Radio: "radio", Spots: "spots", "Call files": "entry", Import: "files" } as const)[place])
    // Once the panel is there.
    setTimeout(() => [...document.querySelectorAll("h3")].find((h) => h.textContent === place)?.scrollIntoView({ block: "start" }), 50)
  }
  const shownTiles = tilesFor(tiles, line, check?.problems.map((p) => p.field) ?? [], contest !== null, inBox)

  const topButtons: Record<ButtonId, React.ReactNode> = {
    map: <Button variant="ghost" size="sm" aria-pressed={mapShown} onClick={() => showMap(!mapShown)}>{mapOpen ? "Back to log" : "Map"}</Button>,
    activity: <Button variant="ghost" size="sm" onClick={() => (alone ? setStatus("Activity lists stations that were heard, so it stays closed while you enter a contest as unassisted") : setActivity(true))}>Activity</Button>,
    contest: <Button variant="ghost" size="sm" onClick={() => setContestOpen(true)} aria-pressed={!!contest}>{contest ? `Contest: ${contest.id}` : "Contest"}</Button>,
    awards: <Button variant="ghost" size="sm" onClick={() => setAwards(true)}>Awards</Button>,
    correct: <Button variant="ghost" size="sm" onClick={() => setCorrecting(true)}>Correct contacts</Button>,
    qsl: <Button variant="ghost" size="sm" onClick={() => setQslOpen(true)}>QSL</Button>,
    shared: (
      <Button variant="ghost" size="sm" onClick={() => setSharedOpen(true)}>
        Shared log{badge && <span className={cn("ml-1 text-xs", badgeBad ? "text-amber" : "text-muted")}>({badge})</span>}
      </Button>
    ),
  }
  const sessionPane = (
            <SessionPanel session={session} place={(call) => places.current.get(call)} field={FIELD} onClear={() => setSession(new Map())} onCall={(call) => {
              setRulesOpen(null)
              setMapOpen(false)
              setSearching(true)
              setQuery(`call:${call}`)
            }} />
  )
  const hasSpots = bus.spotsOn || !!bus.clusters?.length || bus.parksOn === true || bus.floraOn === true
  const mapPane = (
            <LogMap center={center} radioBand={dialBand} tuned={tuned} onMenu={openMenu} contacts={rows} spots={spots} home={info?.profile?.grid} own={info?.profile?.call} onLookup={(call) => {
              setMapOpen(false)
              setSearching(true)
              setQuery(`call:${call}`)
            }} nearPlaces={backend.nearPlaces} here={hereGrid} onAt={(reference) => setLine((now) => ({ ...now, myRef: withPlace(now.myRef, reference, true) }))} sources={readQslSources()}
              selectedSpot={selectedSpot} onSpot={selectSpot} onDraft={draftSpot} onContact={setContactId}
              slots={(award, mode) => backend.awardSlots(award, readQslSources(), mode)} sky={backend} streets={backend} offline={offline} report={setStatus} />
  )
  const logPane = <LogTable whole={!searching || !query.trim()} onSetup={() => setRulesOpen("setup")} rows={rows} sort={logSort} onSort={setLogSort} onOpen={setContactId} />
  const bandBars = (<ActivityBars counts={counts} band={chosenBand} onBand={(b) => (b || !bandMap) && setSpotBand(b)}
                around={view.around} onAround={(around) => setView({ around })} grid={info?.profile?.grid ?? ""} fits={fitsMode} offline={offline} backend={backend} />)
  const spotsPane = (
            <div className={cn("flex min-h-0 flex-col", spotsOnly || space.on ? "min-w-0 flex-1" : "w-[38rem] max-w-[60%] shrink-0 ml-auto border-l border-line")}>
              <div className="flex flex-wrap items-center gap-2 px-2 py-1 text-sm">
                <Button variant="ghost" size="sm" aria-expanded={view.controls} onClick={() => setView({ controls: !view.controls })}>{view.controls ? "▾ Fewer controls" : "▸ Controls"}</Button>
                <Button variant={spotsOnly ? "outline" : "ghost"} size="sm" aria-pressed={spotsOnly} title="Hide the log and the entry line" onClick={() => setSpotsOnly(!spotsOnly)}>{spotsOnly ? "Show the log" : "Spots only"}</Button>
                {!view.controls && <span className="min-w-0 truncate text-xs text-muted">{[chosenBand || "All bands", spotMode, spotShow !== "all" && SHOW[spotShow], FEEDS.find(([f]) => f && f === spotFeed)?.[1], `${spots.length} shown`].filter(Boolean).join(" · ")}</span>}
                {filtered && <Button variant="ghost" size="sm" onClick={() => {
                  setSpotBand("")
                  setChoices({})
                }}>Reset filters</Button>}
              </div>
              {view.controls && <div className="flex min-h-16 flex-wrap items-center gap-2 overflow-y-auto px-2 py-1">
                <select aria-label="Spot band" className={FIELD} value={bandMap ? mapBand : spotBand} onChange={e => setSpotBand(e.target.value)}>
                  {!bandMap && <option value="">All bands</option>}
                  {(bandMap ? Object.keys(BANDS) : [...new Set([spotBand, ...bus.spots.map(s => s.band)])].filter(Boolean).sort()).map(b => <option key={b}>{b}</option>)}
                </select>
                <select aria-label="Spot mode" className={FIELD} value={spotMode} onChange={e => choose({ mode: e.target.value })}>
                  <option value="">All modes</option>
                  {MODE_GROUPS.map(m => <option key={m}>{m}</option>)}
                  {[...new Set([spotMode, ...bus.spots.map(s => s.mode)])].filter(m => m && !MODE_GROUPS.includes(m)).sort().map(m => <option key={m}>{m}</option>)}
                </select>
                <select aria-label="Spot feed" className={FIELD} value={spotFeed} onChange={e => choose({ feed: e.target.value as Feed })}>
                  {FEEDS.map(([feed, name]) => <option key={feed} value={feed}>{name}</option>)}
                </select>
                <select aria-label="Spots shown" className={FIELD} value={spotShow} onChange={e => choose({ show: e.target.value as Show })}>
                  {Object.entries(SHOW).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
                </select>
                <Button variant={follow ? "outline" : "ghost"} size="sm" aria-pressed={follow} title="Show the band and mode of the radio" onClick={() => {
                  localStorage.setItem(SPOT_FOLLOW_KEY, follow ? "off" : "on")
                  setFollow(!follow)
                }}>Follow radio</Button>
                <label className="flex items-center gap-1 text-xs text-muted" title="Keep separate filters for each band">
                  <input type="checkbox" checked={view.perBand} onChange={(e) => {
                    // What is on the screen stays as it is.
                    setChoices((all) => withChoice(all, e.target.checked, chosenBand, choiceOf(all, view.perBand, chosenBand)))
                    setView({ perBand: e.target.checked })
                  }} />Separate for each band</label>
                <div role="group" aria-label="Spot view" className="flex">
                  {LOOKS.map(([look, name]) => <Button key={look} variant={view.look === look ? "outline" : "ghost"} size="sm" aria-pressed={view.look === look} onClick={() => setView({ look })}>{name}</Button>)}
                </div>
                {view.look === "tiles" && (
                  <label className="flex items-center gap-1 text-xs text-muted">Entity
                    <select className={FIELD} value={view.entity} onChange={(e) => setView({ entity: e.target.value as TileEntity })}>
                      {TILE_ENTITY.map(([value, name]) => <option key={value} value={value}>{name}</option>)}
                    </select>
                  </label>
                )}
                <label className="flex items-center gap-1 text-xs text-muted"><input type="checkbox" checked={view.onTop} onChange={(e) => setView({ onTop: e.target.checked })} />Keep on top</label>
                <label className="flex items-center gap-1 text-xs text-muted" title="How many stations are on each band"><input type="checkbox" checked={view.bars} onChange={(e) => setView({ bars: e.target.checked })} />Band activity</label>
                <label className="flex items-center gap-1 text-xs text-muted"><input type="checkbox" checked={view.clearOnBand} onChange={(e) => setView({ clearOnBand: e.target.checked })} />Clear on a new band</label>
                <label className="flex items-center gap-1 text-xs text-muted" title="Stations that your own receivers heard in the last 15 minutes come first"><input type="checkbox" checked={view.heardFirst} onChange={(e) => setView({ heardFirst: e.target.checked })} />Heard by me first</label>
                <label className="flex items-center gap-1 text-xs text-muted" title="The list stands still while the pointer is over it"><input type="checkbox" checked={view.hold} onChange={(e) => setView({ hold: e.target.checked })} />Pause under the pointer</label>
                <Button variant="ghost" size="sm" onClick={() => backend.clearSpots()}>Clear</Button>
                {bus.parksOn && <Button variant="ghost" size="sm" onClick={() => setRulesOpen("parks")}>Parks…</Button>}
                <Button variant="ghost" size="sm" onClick={() => setRulesOpen("rules")}>Rules…</Button>
                <Button variant="ghost" size="sm" onClick={() => setRulesOpen("alerts")}>{alerts.on ? "Alerts on…" : "Alerts…"}</Button>
                {view.look === "list" && <Button variant="ghost" size="sm" onClick={() => setRulesOpen("columns")}>Columns…</Button>}
                <span className="text-xs text-muted">{spots.length} of {roster.rows.length + roster.hidden}{still.current && still.current !== roster && ", held"}</span>
                {session.size > 0 && <Button variant="ghost" size="sm" onClick={() => setRulesOpen("session")}>Heard…</Button>}
                <Button variant="outline" size="sm" disabled={spotSel < 0} onClick={() => draftSpot(spots[spotSel]) && sayPicked(spots[spotSel])}>Draft</Button>
                <Button variant="ghost" size="sm" aria-haspopup="menu" disabled={spotSel < 0} onClick={(e) => openMenu(e, spotSel, "call")}>Actions…</Button>
                <Button size="sm" disabled={!line.call.trim() || !line.freqHz || posting}
                  onClick={() => {
                    if (!line.freqHz) return
                    setPublicNote("")
                    setPostError("")
                    setPost({ call: line.call.trim().toUpperCase(), hz: line.freqHz, session: bus.clusterSession, cluster: bus.cluster })
                  }}>Post spot…</Button>
              </div>}
              {goes && <p aria-label="Where the spot goes" className="border-b border-line px-2 py-1 text-xs text-muted">{goes}</p>}
              {best && (
                <div role="group" aria-label="Next station" className="flex flex-wrap items-center gap-1 border-b border-line px-2 py-1 text-xs">
                  <span className="mr-auto" title="An estimate from the spots shown">Next: {nextText(best)}</span>
                  <Button size="sm" variant="ghost" onClick={() => selectSpot(spotKey(best))}>Select</Button>
                  <Button size="sm" variant="ghost" title="Leaves it out for 10 minutes" onClick={() => setPassed(new Map(passed).set(passKey(best), Date.now()))}>Skip</Button>
                </div>
              )}
              <ScanBar scans={scans} radios={["", ...(bus.radios ?? []).map((r) => r.name)].map((name) => ({ name, stop: scanStop(name) }))} count={scanStops.length} ears={earsText(spots, bus.receivers ?? [])} settings={scanSettings} field={cn(FIELD, "h-7 font-sans")}
                onSettings={(change) => {
                  const next: ScanSettings = { ...scanSettings, ...change }
                  setScanSettings(next)
                  saveScan(localStorage, next)
                }}
                onStart={(radio) => takeStep(radio, startScan(scanSeen(radio)))}
                onGoOn={(radio) => scans[radio] && takeStep(radio, goOn(scans[radio], scanSeen(radio)))}
                onStop={(radio) => endScan(radio, "you stopped it")} />
              <HintList hints={hints} muted={mutedHints} onShow={(key) => {
                const at = spots.findIndex((s) => spotKey(s) === key)
                if (at < 0) setStatus("The filters hide that spot")
                else setSpotSel(at)
              }} onMute={(kind, on) => {
                const next = on ? [...mutedHints, kind] : mutedHints.filter((k) => k !== kind)
                setMutedHints(next)
                saveMuted(localStorage, next)
              }} />
              {view.bars && bandBars}
              <DecoderStrip decoders={heardBus.decoders ?? []} off={offPrograms} onOff={setOffPrograms} followed={followed} follow={followDecoder} onFollow={(on) => {
                localStorage.setItem(DECODER_FOLLOW_KEY, on ? "on" : "off")
                setFollowDecoder(on)
              }} />
              <div className="flex min-h-48 flex-1 flex-col" onPointerEnter={() => setPointing(true)} onPointerLeave={() => setPointing(false)}>
              {bandMap
                ? <BandMap spots={spots} markOf={markOf} band={mapBand} dialHz={rigDial(bus)?.freqHz ?? null} selected={spotSel} onSelect={setSpotSel} onQsy={qsyTo} tuned={tuned} onMenu={openMenu} />
                : view.look === "tiles"
                ? <SpotTiles spots={spots} entity={view.entity} markOf={markOf} tuned={tuned} flash={flash} heard={bus.spots.length > 0} selected={spotSel} onSelect={setSpotSel} onQsy={qsyTo} onMenu={openMenu} />
                : <SpotPane tuned={tuned} flash={flash} onMenu={openMenu} layout={layout} home={home} onLayout={setLayout} spots={spots} markOf={markOf} heard={bus.spots.length > 0} myRef={line.myRef} selected={spotSel} onSelect={setSpotSel} onQsy={qsyTo} />}
              </div>
            </div>
  )
  const drawPanel = (id: PanelId): React.ReactNode => {
    const note = (text: string) => <p className="px-3 py-4 text-sm text-muted">{text}</p>
    switch (id) {
      case "map": return <div className="flex min-h-0 flex-1">{mapPane}</div>
      case "log": return logPane
      case "spots": return alone ? note("Hidden: this entry is unassisted.") : hasSpots ? spotsPane : note("Spots are off. Turn them on in Settings, under Spots.")
      case "bands": return bandBars
      case "decodes": return <div className="p-2">{sessionPane}</div>
      case "confirm": return <ConfirmPane backend={backend} sources={readQslSources()} at={totals} />
      case "alerts": return past.length === 0 ? note(alerts.on ? "No alerts yet." : "Alerts are off. Turn them on with Alerts… above the spots.") : (
        <ul aria-label="Alerts since the window opened" className="p-1 text-xs">
          {past.map((n) => (
            <li key={n.id} className="flex items-baseline gap-2 px-1 py-0.5">
              <span className="font-mono text-muted">{n.at}</span>
              <span className="min-w-0 flex-1 break-words">{n.text}</span>
              {n.spot && <Button size="sm" variant="ghost" className="h-6 px-1.5 text-xs" aria-label={`Show the spot of ${n.spot.call}`} onClick={() => showAlerted(n.spot!)}>Show</Button>}
            </li>
          ))}
        </ul>
      )
    }
  }

  const otherLine = second !== null && waiting && (
    <OtherLine name={radio ? "" : second} waiting={waiting} bus={busOf(ownBus, radio ? "" : second)} sends={ownBus.message?.phase === "sending" && lastMessage.current?.id === ownBus.message.requestId && lastMessage.current.radio === (radio ? "" : second)} onChange={changeRadio} onClose={radio ? null : () => giveLine(null)} />
  )

  return (
    <UnitsContext value={units}>
      <div className="flex h-full flex-col print:hidden">
        {backend.practice && <PracticeBar practice={backend.practice} />}
        <AppBar
          app="FathomLogger" preview={backend.preview ? "Preview contacts are made up and are not kept" : undefined} className={cn(spotsOnly && "hidden")}
          clock={<Clock local={clockHere} onLocal={(local) => {
            localStorage.setItem(CLOCK_KEY, local ? "local" : "utc")
            setClockHere(local)
          }} />}
          helpOpen={keys} onHelp={() => openHelp(null)} settingsOpen={drawer} onSettings={() => setDrawer(true)}
          actions={<>
            {files?.files.filter((f) => f.toolbar).map((f) => (
              <Button key={f.path} variant="ghost" size="sm" className="max-w-40" title={`Open ${f.path} again. ${f.problem ?? logFileNote(f)}`} onClick={() => withFiles(backend.changeLogFile(f, "load"))}>
                <span className="truncate">↻ {f.name}</span>{f.problem && <span className="ml-1 text-amber">!</span>}
              </Button>
            ))}
            {buttons.order.filter((id) => !buttons.hidden.includes(id)).map((id) => <Fragment key={id}>{topButtons[id]}</Fragment>)}
            <Button variant="ghost" size="sm" title="Log files, activations, parks near you, best bands, antennas and recordings" onClick={() => setToolsOpen(true)}>Tools</Button>
            <Button variant="ghost" size="sm" title="Arrange the window and its buttons" onClick={() => setRulesOpen("arrange")}>Layout…</Button>
          </>}
        >
          <label className="flex items-center gap-2 text-sm text-muted">
            Frequency
            <input
              name="freq"
              readOnly={!!dial}
              title={dial ? "From the radio" : undefined}
              aria-label="Frequency in MHz"
              aria-invalid={problemFor("freqHz") ? true : undefined}
              className={cn(FIELD, "w-28")}
              value={freqText}
              onChange={(e) => {
                setConfirmDupe(false)
                setClearArmed(false)
                setFreqText(e.target.value)
                const freqHz = parseFrequency(e.target.value)
                setLine((old) => ({ ...old, freqHz, ...(freqHz !== null && old.band && { band: undefined }) }))
              }}
            />
            MHz
          </label>
          <label className="flex items-center gap-2 text-sm text-muted">
            Mode
            <input
              name="mode"
              readOnly={!!dial && !isDataMode(dial.mode)}
              title={!dial ? undefined : isDataMode(dial.mode) ? "The radio only reports a data mode. Enter the actual mode, such as FT8" : "From the radio"}
              aria-label="Mode"
              className={cn(FIELD, "w-20 uppercase")}
              value={line.mode}
              onChange={(e) => {
                const mode = e.target.value.toUpperCase()
                setLine((old) => changeMode(old, mode))
                setConfirmDupe(false)
                setClearArmed(false)
              }}
            />
          </label>
          <span className="font-mono text-sm" aria-label="Band">
            {check?.band ?? "—"}
          </span>
          {antenna && <Button size="sm" variant="outline" title="The antenna in use, as you entered it. Press to change it" onClick={() => setAntennasOpen(true)}>{antenna}</Button>}
          {alerts.mute && <Button size="sm" variant="outline" title="All sound of this app is muted. Press to unmute (Alt+N)" onClick={() => changeAlerts({ ...alerts, mute: false })}>Muted</Button>}
          <Button size="sm" variant="outline" aria-pressed={!!capture}
            title="Keep this contact's frequency and mode while the radio is tuned elsewhere"
            onClick={() => {
              setCapture(capture ? null : "manual")
              setConfirmDupe(false)
              setStatus(capture ? "Frequency and mode follow the radio again" : "Frequency and mode are held for this contact")
            }}>
            {capture ? "Release frequency" : "Hold frequency"}
          </Button>
          <Button size="sm" variant="outline" title="Keep the frequency and the start time for a long phone contact (Alt+P)" onClick={pinPhone}>Start phone contact</Button>
          <Button size="sm" variant="outline" aria-pressed={satellite}
            title="Log contacts through a satellite, with its name and downlink"
            onClick={() => {
              setConfirmDupe(false)
              if (satellite) setLine(({ satellite: _, downHz: __, ...direct }) => direct)
              else setLine((old) => ({ ...old, satellite: "", downHz: null }))
              setStatus(satellite ? "Satellite entry is off" : "Enter the satellite's name. The radio no longer fills in the frequency.")
            }}>
            Satellite
          </Button>
          {apps.length > 0 && (
            <ul aria-label="Connected apps" className="flex flex-wrap items-center gap-x-3 gap-y-1">
              {apps.map((app) => (
                <li key={app.label} className="flex items-center gap-1 text-xs text-muted" title={appWords(app)}>
                  <span role="img" aria-label={appWords(app)} className={cn("inline-block size-2.5 rounded-full bg-ink", app.owner && "ring-2 ring-amber ring-offset-1 ring-offset-panel")} />
                  {app.label}
                </li>
              ))}
            </ul>
          )}
          {info?.profile
            ? <span className="min-w-0 truncate text-sm text-muted" title={`My callsign. Logbook: ${info.path}`}>{info.profile.call}{info.profile.activity && ` · ${info.profile.activity}`}</span>
            : <Button variant="outline" size="sm" className="text-amber" onClick={() => openSettings("station")}>Set my callsign…</Button>}
          {info?.profile && <Button variant="outline" size="sm" title="Change operator (Ctrl+O)" onClick={() => setSeatOpen(true)}>Operator: {seatLabel(info.profile.operator ?? info.profile.call, info.seat)}</Button>}
          {offline && <Button variant="outline" size="sm" title="This app uses no internet. Change it in Settings, under System" onClick={() => openSettings("system")}>Offline</Button>}
        </AppBar>

        <section aria-label="Entry line" className="border-b border-line px-4 py-3">
          {radio && !spotsOnly && otherLine}
          {second !== null && !spotsOnly && <p className="mb-1 text-xs font-medium">{radioName(radio)}{radio && !rigDial(bus) && <span className="ml-2 font-normal text-amber">Its station or radio is not responding</span>}</p>}
          <div className={cn("flex flex-wrap items-end gap-2", spotsOnly && "hidden")}>
            {shownTiles.map((field) => (
              <label key={field} title={HINTS[field]} style={{ [field === "comment" ? "minWidth" : "width"]: `${tiles.widths[field]}rem` }} className={cn("flex max-w-full flex-col gap-1 text-xs text-muted", field === "comment" && "flex-1")}>
                {LABELS[field]}
                <input
                  ref={(el) => {
                    fieldRefs.current[field] = el
                    if (field === "call") callRef.current = el
                  }}
                  name={field}
                  autoComplete="off"
                  spellCheck={false}
                  aria-invalid={line[field] && problemFor(field) ? true : undefined}
                  className={cn(
                    FIELD,
                    field === "call" && dupe && "text-muted line-through",
                    field === "comment" && "font-sans",
                  )}
                  value={line[field]}
                  placeholder={field === "exchangeRcvd" && suggested ? suggested : field === "exchangeSent" && sending ? sending : undefined}
                  onChange={(e) => edit(field, e.target.value)}
                  onKeyDown={onEntryKey}
                  onFocus={() => setInBox(field)}
                  onBlur={() => {
                    setInBox(null)
                    if (field === "call" && lookup?.auto) lookUp(false)
                  }}
                />
              </label>
            ))}
            <Button size="sm" className="h-8" title="Log this contact (Enter)" onClick={() => void submit()}>Log contact</Button>
          </div>
          {!radio && !spotsOnly && otherLine}
          {voice?.on && !spotsOnly && <VoiceBar backend={backend} view={voice} onKeep={(seconds) => keepHeard(seconds, null)} onOpen={() => setVoiceOpen(true)} onSaid={setStatus} />}
          {line.startMs !== undefined && !spotsOnly && (
            <PinnedContact
              line={line}
              local={localTime}
              field={cn(FIELD, "h-8")}
              problem={problemFor("started")?.message}
              onLocal={(local) => {
                localStorage.setItem(LOCAL_TIME_KEY, local ? "local" : "utc")
                setLocalTime(local)
              }}
              onLine={(next) => {
                setConfirmDupe(false)
                setClearArmed(false)
                setLine(next)
                if (next.freqHz !== line.freqHz) setFreqText(formatFrequency(next.freqHz))
              }}
              onMode={(mode) => {
                setConfirmDupe(false)
                setLine((old) => changeMode(old, mode))
              }}
              onUnpin={() => {
                setConfirmDupe(false)
                setLine(({ startMs: _, endMs: __, band: ___, submode: ____, ...rest }) => rest)
                setStatus("The contact will be logged at the time you save it. Frequency and mode are still held")
              }}
              onKeyDown={onEntryKey}
            />
          )}
          {satellite && (
            <SatelliteFields
              name={line.satellite ?? ""}
              downHz={line.downHz ?? null}
              problem={problemFor("satellite")?.message}
              overhead={bus.overhead ?? []}
              onKeyDown={onEntryKey}
              onChange={(next) => {
                setConfirmDupe(false)
                setClearArmed(false)
                setLine((old) => (old.satellite === undefined ? old : { ...old, ...next }))
              }}
            />
          )}
          {/* Over the page, so an arriving alert never moves a spot under the pointer. */}
          <div role="status" aria-label="Alerts" className="pointer-events-none fixed bottom-4 right-4 z-[5] w-96 max-w-[90vw]">
            {notices.map((n) => (
              <p key={n.id} className="pointer-events-auto mt-2 flex items-center gap-2 rounded border border-amber bg-panel px-2 py-1 text-sm shadow-lg">
                <span className="font-mono text-xs text-muted">{n.at}</span>
                <span className="min-w-0 flex-1 break-words">{n.text}</span>
                {n.spot && <Button size="sm" variant="ghost" aria-label={`Show the spot of ${n.spot.call}`} onClick={() => showAlerted(n.spot!)}>Show</Button>}
                <Button size="sm" variant="ghost" aria-label={`Dismiss the alert ${n.text}`} onClick={() => setNotices((shown) => shown.filter((other) => other.id !== n.id))}>×</Button>
              </p>
            ))}
          </div>
          <p className="mt-2 min-h-5 text-sm" role="status" aria-live="polite">
            {line.operator !== undefined && (
              <span className="mr-3 text-amber">For {operatorName(line.operator)}</span>
            )}
            {capture && capture !== "manual" && Number.isFinite(new Date(capture.heardMs).getTime()) && (
              <span className="mr-3 font-mono text-xs text-muted">
                Spot · {capture.call} · {capture.reporter} · {utcClock(new Date(capture.heardMs))} UTC
                {line.startMs === undefined && <Button size="sm" variant="ghost" className="ml-1" onClick={() => setLine((old) => ({ ...old, startMs: capture.heardMs }))}>Start when heard</Button>}
              </span>
            )}
            {offeredGrid && (
              <label className="mr-3 inline-flex items-center gap-1 text-xs">
                <input type="checkbox" checked={useGrid} onChange={e => setUseGrid(e.target.checked)} />
                Log reported grid {offeredGrid}
              </label>
            )}
            {dupe && !confirmDupe ? (
              <span className="text-muted">
                Duplicate: worked {dupe.call} at {dupe.time} on {dupe.band} {dupe.mode}
              </span>
            ) : line.call && problemFor("call") ? (
              <span className="text-muted">{problemFor("call")?.message}</span>
            ) : check?.contest && line.call ? (
              <span className={check.contest.newMultiplier || check.contest.bandChange || check.contest.notCounted ? "text-amber" : "text-muted"}>{checkNote(check.contest, contest?.definition?.negative)}</span>
            ) : null}
            {status && <span className="ml-3">{status}</span>}
            {parkSpot && Date.now() < parkSpot.untilMs && (
              <Button size="sm" variant="ghost" className="ml-2" onClick={() => {
                setPublicNote(parkSpot.note)
                setPostError("")
                setPost({ call: parkSpot.call, hz: parkSpot.hz, session: bus.clusterSession, cluster: bus.cluster, park: parkSpot.key })
              }}>Post a spot for {parkSpot.reference}…</Button>
            )}
          </p>
          {moved && moved.slice(0, 4) !== gridKept && (
            <p role="status" className="mt-1 flex flex-wrap items-center gap-2 text-sm">
              <span>GPS says you are in <span className="font-mono">{moved}</span>. {ownGrid ? <>New contacts are logged from <span className="font-mono">{ownGrid}</span>.</> : "No grid square is set."}</span>
              <Button size="sm" onClick={() => {
                backend.saveProfile({ ...profileFields(info!.profile), grid: moved })
                  .then((saved) => { setInfo(saved); setStatus(`New contacts are logged from ${moved}.`) })
                  .catch((error) => setStatus(error instanceof Error ? error.message : String(error)))
              }}>Use {moved}</Button>
              <Button size="sm" variant="outline" onClick={() => setGridKept(moved.slice(0, 4))}>{ownGrid ? `Keep ${ownGrid}` : "Not now"}</Button>
            </p>
          )}
          {waitingSpots.length > 0 && (
            <ul aria-label="Spots waiting for a cluster" className="mt-1 space-y-1 text-sm">
              {waitingSpots.map((s) => (
                <li key={s.id} className="flex flex-wrap items-center gap-2">
                  <span>Spot of <span className="font-mono">{s.call}</span> {formatFrequency(s.hz)}{s.note && ` “${s.note}”`}</span>
                  <span className="text-xs text-muted">{waitingNote(s, Date.now())}{!bus.cluster && ", waiting for a cluster"}</span>
                  <Button size="sm" disabled={!bus.cluster || posting} title={bus.cluster ? `Send to ${bus.cluster}` : "Connect a cluster in Settings"} onClick={() => sendWaiting(s)}>Send now</Button>
                  <Button size="sm" variant="outline" onClick={() => keepWaiting(waitingSpots.filter((other) => other.id !== s.id))}>Drop</Button>
                </li>
              ))}
            </ul>
          )}
          {parked.length > 0 && (
            <ul aria-label="Contacts set aside" className="mt-1 space-y-1 text-sm">
              {parked.map((d) => (
                <li key={d.id} className="flex flex-wrap items-center gap-2">
                  <span className="font-mono">{parkedLabel(d)}</span>
                  <span className="text-xs text-muted">parked {utcClock(new Date(d.parkedMs))} UTC</span>
                  <Button size="sm" onClick={() => openParked(d)}>Open</Button>
                  <Button size="sm" variant="outline" onClick={() => keepParked(parked.filter((other) => other.id !== d.id))}>Remove</Button>
                </li>
              ))}
            </ul>
          )}
          {bus.drafts.length > 0 && (
            <ul aria-label="Contacts from other apps" className="mt-1 space-y-1 text-sm">
              {bus.drafts.map((d) => (
                <li key={d.id} className="flex flex-wrap items-center gap-2">
                  <span className="font-mono">{d.spot.call} {d.spot.mhz} {d.spot.mode}</span>
                  <span className="min-w-0 truncate text-xs text-muted">{d.spot.reporter}, {utcClock(new Date(d.spot.heardMs))} UTC{d.spot.comment && ` · ${d.spot.comment}`}</span>
                  <Button size="sm" onClick={() => openDraft(d)}>Open</Button>
                  <Button size="sm" variant="outline" onClick={() => dropDraft(d.id)}>Dismiss</Button>
                </li>
              ))}
            </ul>
          )}
          {live.view && live.view.passed.length > 0 && (
            <ul aria-label="Spots from other operators" aria-live="polite" className="mt-1 space-y-1 text-sm">
              {live.view.passed.map((p) => (
                <li key={p.id} className="flex flex-wrap items-center gap-2">
                  <span>{passedLine(p)}</span>
                  {p.spot.comment && <span className="min-w-0 truncate text-xs text-muted">{p.spot.comment}</span>}
                  <Button size="sm" onClick={() => { if (draftSpot(fromPassed(p))) putAway(p.id) }}>Draft</Button>
                  <Button size="sm" variant="outline" onClick={() => qsyTo(fromPassed(p), true).catch((e) => setStatus(String(e)))}>Tune</Button>
                  <Button size="sm" variant="outline" onClick={() => putAway(p.id)}>Dismiss</Button>
                </li>
              ))}
            </ul>
          )}
          {(aids.matches.length > 0 || aids.neighbours.length > 0 || aids.history || aids.country || aids.mobile) && (
            <div aria-label="Call aids" className="mt-1 flex flex-wrap items-center gap-x-4 gap-y-1 font-mono text-xs text-muted">
              {aids.mobile ? <span aria-label="Country">{aids.mobile}</span> : null}
              {aids.country && (
                <span aria-label="Country">
                  {countryLine(aids.country)}
                  {countryNews(aids.country) && <span className="text-amber"> · {countryNews(aids.country)}</span>}
                </span>
              )}
              {aids.matches.length > 0 && (
                <span aria-label="Check partial">
                  Check:{" "}
                  {aids.matches.map((c) => (
                    <button
                      key={c}
                      type="button"
                      tabIndex={-1}
                      className={cn("mr-2 hover:text-ink", c === line.call.trim().toUpperCase() && "text-ink")}
                      onClick={() => {
                        edit("call", c)
                        focusCall()
                      }}
                    >
                      {c}
                    </button>
                  ))}
                </span>
              )}
              {aids.neighbours.length > 0 && (
                <span aria-label="One character away">
                  N+1:{" "}
                  {aids.neighbours.map((c) => (
                    <button
                      key={c}
                      type="button"
                      tabIndex={-1}
                      className="mr-2 text-amber hover:text-ink"
                      onClick={() => {
                        edit("call", c)
                        focusCall()
                      }}
                    >
                      {c}
                    </button>
                  ))}
                </span>
              )}
              {aids.history && (
                <span aria-label="Call history">
                  Last time: {historyLine(aids.history)}
                  {suggested && !line.exchangeRcvd ? " · Alt+E uses it" : ""}
                </span>
              )}
            </div>
          )}
          {!spotsOnly && lookup !== null && lookup.on.length > 0 && looksWhole(line.call) && (
            <StationFound found={found} looking={looking} onLookUp={() => lookUp(found !== null)} />
          )}
          {!spotsOnly && <ListedLine backend={backend} call={line.call} reference={line.theirRef} renew={drawer} />}
          {!spotsOnly && kindNow && (
            <p className="mt-1 font-mono text-xs text-muted" aria-label="Function keys">
              {second !== null && `${radioName(radio)}: `}{keyStrip(keysOf(messages[kindNow], contestMode))}
              {kindNow === "cw" && messages.cw.wpm !== null && ` · ${messages.cw.wpm} wpm`}
              {bus.connected && !bus.messages ? " · Fathom Station is too old to send messages" : ""}
            </p>
          )}
          {typing && (kindNow === "cw" || kindNow === "digital") && !spotsOnly && (
            <TypedText onSend={sendTyped} onStop={stopMessage} onClose={() => {
              setTyping(false)
              focusCall()
            }} />
          )}
          {bus.voice && (!spotsOnly || vox !== "off") && (vox !== "off" || bus.voice.sending !== "" || messageKindFor(line.mode) === "voice") && (
            <SenderBar sender={bus.voice} onArm={armVox} talkKey={talkKey} talk={talk} onStop={() => stopMessage()} />
          )}
          {contest && !spotsOnly && kindNow && (
            <div role="group" aria-label="Contest mode" className="mt-1 flex flex-wrap items-center gap-2 text-xs text-muted">
              <span>Contest mode</span>
              {(["off", "run", "search"] as const).map((m) => (
                <Button key={m} size="sm" variant={contestMode === m ? "default" : "outline"} aria-pressed={contestMode === m} onClick={() => {
                  setContestMode(m)
                  focusCall()
                }}>
                  {m === "off" ? "Off" : m === "run" ? "Run" : "Search"}
                </Button>
              ))}
              {contestMode === "run" && (
                <>
                  <label className="flex items-center gap-1">
                    <input type="checkbox" checked={repeatCq} onChange={(e) => setRepeatCq(e.target.checked)} />
                    Repeat CQ, listening
                  </label>
                  <select aria-label="Seconds between CQs" className={cn(FIELD, "h-7 w-16")} value={cqPause} onChange={(e) => {
                    endCqs()
                    localStorage.setItem(CQ_PAUSE_KEY, e.target.value)
                    setCqPause(Number(e.target.value))
                  }}>
                    {[1, 2, 3, 4, 5, 6, 8, 10, 15].map((n) => <option key={n} value={n}>{n} s</option>)}
                  </select>
                </>
              )}
              {contestMode !== "off" && (
                <span className="font-mono" aria-label="What Enter does">
                  {stepWords(nextStep(contestMode, line.call, line.exchangeRcvd, told), messages[kindNow!], contestMode, repeatCq)}
                </span>
              )}
              {kindNow === "voice" && serialSlot && !keysOf(messages.voice, contestMode).some((k) => k.key === "F2" && /\{EXCH\}/i.test(k.text)) && (
                <span>F2 plays one fixed recording. To have it say your serial number, add {"{EXCH}"} to it in Settings, Entry and messages.</span>
              )}
              {cqLine && <span className="font-mono text-amber">{second !== null && cqs.current ? `${radioName(cqs.current.radio)}: ` : ""}{cqLine}</span>}
              {((ownBus.radios?.length ?? 0) > 0 || second !== null) && (
                <label className="ml-2 flex items-center gap-1">
                  Second line for
                  <select className={cn(FIELD, "h-7 font-sans")} value={second ?? ""} onChange={(e) => giveLine(e.target.value || null)}>
                    <option value="">no radio</option>
                    {[...new Set([...(second ? [second] : []), ...(ownBus.radios ?? []).map((r) => r.name)])].map((name) => <option key={name}>{name}</option>)}
                  </select>
                </label>
              )}
            </div>
          )}
          {contest && (
            <p className="mt-1 font-mono text-xs text-muted" aria-label="Contest score">
              {score ? scoreLine(contest.id, score, multiplied(contest)) : `${contest.id} · counting…`}
              {score ? <span className="ml-3">{rateLine(score.rates, score.onLimit)}</span> : null}
              {score && planLine(contest, score, Date.now()) && <span className="ml-3">{planLine(contest, score, Date.now())}</span>}
              {contest.definition?.qtc && <Button size="sm" variant="outline" className="ml-3 font-sans" title="Send or take QTCs (Alt+Q)" onClick={() => setQtcOpen(true)}>QTC…</Button>}
              <label className="ml-3 inline-flex items-center gap-1 font-sans" title="Hide spots in every app, and calls copied from CW. Many contests count both as assistance">
                <input type="checkbox" checked={alone} onChange={(e) => turnAlone(e.target.checked)} />
                Unassisted
              </label>
              {showAgain && <Button size="sm" variant="ghost" className="ml-2 font-sans" onClick={() => setShowAgain(false)}>Stay unassisted</Button>}
            </p>
          )}
          {(activating || fieldMode) && (
            <div className="mt-1 flex flex-wrap items-baseline gap-x-3 font-mono text-xs text-muted" aria-label="Activation progress">
              {underway(outings, line.myRef, info?.profile?.call ?? "", Date.now()).map((at) => (
                <span key={at.reference}>{progressLine(at.reference, at.outing, outingGoal, Date.now())}</span>
              ))}
              {fieldMode === "hunt" && <span>Hunting: only parks and summits not worked today are listed</span>}
              {also.length > 0 && (
                <Button size="sm" variant="ghost" className="font-sans" onClick={() => setNearOpen(true)}>
                  {also.length === 1 ? `${also[0].reference} is close too` : `${also.length} other parks are close`}. Are you in both?
                </Button>
              )}
              <BatteryNote field={cn(FIELD, "h-7")} />
              <Button size="sm" variant="ghost" className="font-sans" onClick={() => setOutingsOpen(true)}>Activations…</Button>
              <Button size="sm" variant="ghost" className="font-sans" onClick={() => setNearOpen(true)}>Near me…</Button>
            </div>
          )}
        </section>

        {searching && (
          <div className="flex flex-col gap-2 border-b border-line px-4 py-2">
            <div className="flex items-center gap-2">
            <input
              ref={searchRef}
              aria-label="Search the log"
              placeholder="Call, park, grid or comment"
              className={cn(FIELD, "w-80 font-sans")}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
            <span className="text-xs text-muted">Combine with call:K1*, grid:FN31, band:20m, mode:CW or mode:phone, date:today or date:2026-12, park:US-9998, sat:yes, sat:AO-7, state:CT, cqz:5, confirmed:no or confirmed:wanted · Esc closes</span>
            </div>
            <FilterBar backend={backend} query={query} field={cn(FIELD, "h-7 text-sm")} onQuery={setQuery} />
          </div>
        )}

        {!spotsOnly && (
          <Totals log={totals} spots={bus.spots} query={searching ? query : ""} home={home} units={units} onLast={setContactId}
            onLog={(find) => {
              setMapOpen(false)
              setSearching(find !== "")
              setQuery(find)
            }}
            onAll={() => {
              setSearching(false)
              setQuery("")
            }}
            onEntities={() => setAwards(true)}
            onHeard={() => {
              setMapOpen(false)
              setSpotBand("")
              setChoices({})
            }}
            onHeardEntities={() => setRulesOpen("entities")} />
        )}
        {space.on && !spotsOnly ? <WorkspaceView set={PANELS} all={space} onChange={setSpace} draw={drawPanel} empty="Every panel is hidden. Layout… at the top shows them." /> : (
          <div className="flex min-h-0 flex-1">
            {mapOpen ? mapPane : !spotsOnly && logPane}
            {!mapOpen && hasSpots && !alone && spotsPane}
          </div>
        )}

        {menu && <SpotMenu call={menu.spot.call} actions={spotActions(menu.spot, menu.cell, home, (bus.decoders ?? []).filter((d) => decoderProblem(d, menu.spot, bus.fills === true) === null).map((d) => d.program), othersHere(live.view))} x={menu.x} y={menu.y} onChoose={(a) => actOn(menu.spot, a)} onClose={() => setMenu(null)} />}
        {voiceOpen && voice && (
          <SidePanel title="Voice" wide onClose={() => {
            setVoiceOpen(false)
            // A microphone left open would go on recording unseen.
            void backend.voiceStop()
          }}>
            <VoicePanel backend={backend} view={voice} field={FIELD} talkKey={talkKey} onTalkKey={(code) => {
              localStorage.setItem(TALK_KEY, code)
              setTalkKey(code)
            }} operator={operator} names={recordingsOf([...messages.voice.keys, ...messages.voice.search])}
              onView={setVoice} onUse={(call) => {
                setVoiceOpen(false)
                edit("call", call)
                focusCall()
              }} />
          </SidePanel>
        )}
        {programsOpen && (
          <SidePanel title="Other logging programs" wide onClose={() => setProgramsOpen(false)}>
            <ProgramsPanel backend={backend} field={FIELD} />
          </SidePanel>
        )}
        {filesOpen && (
          <SidePanel title="Log files and backup" wide onClose={() => setFilesOpen(false)}>
            <LogFilesPanel
              view={files}
              field={FIELD}
              onAct={(file, act) => withFiles(backend.changeLogFile(file, act))}
              onFetch={(service) => withFiles(backend.fetchLogbook(service))}
              onAddFile={() => withFiles(backend.chooseLogFile())}
              onBackup={(on) => withFiles(backend.setBackup(on, null))}
              onChooseFolder={() => withFiles(backend.chooseBackup())}
              onRestore={() => withFiles(backend.restoreBackup())}
            />
          </SidePanel>
        )}
        {rulesOpen === "arrange" && (
          <SidePanel title="Arrange the window" wide onClose={() => setRulesOpen(null)}>
            <ArrangePanel all={space} onChange={setSpace} buttons={buttons} onButtons={(next) => {
              saveButtons(localStorage, next)
              setButtonsNow(next)
            }} />
          </SidePanel>
        )}
        {rulesOpen === "setup" && (
          <SidePanel title="Set up logbook" wide onClose={() => setRulesOpen(null)}>
            <SetupPanel onGo={goToStep} steps={setupSteps({ profile: info?.profile ?? null, files, bus, countries: !!countryFile, contacts: totals?.contacts ?? 0 })} />
          </SidePanel>
        )}
        {rulesOpen === "entities" && (
          <SidePanel title="Entities heard" wide onClose={() => setRulesOpen(null)}>
            <HeardEntities spots={bus.spots} onEntity={(entity) => {
              setRulesOpen(null)
              setMapOpen(false)
              setSpotBand("")
              setChoices({})
              setFlash(entity)
              const first = roster.rows.find((s) => s.entity === entity)
              if (first) selectSpot(spotKey(first))
              else setStatus(`The rules hide the spots of ${entity}`)
            }} />
          </SidePanel>
        )}
        {rulesOpen === "session" && (
          <SidePanel title="Stations decoded this session" wide onClose={() => setRulesOpen(null)}>
            {sessionPane}
          </SidePanel>
        )}
        {rulesOpen === "ready" && (
          <SidePanel title="Ready to go offline" wide onClose={() => setRulesOpen(null)}>
            <ReadyPanel backend={backend} bus={bus} countries={!!countryFile} countryPath={countryPath} onCountries={(path) => void keepCountries(path)} onTaken={() => {
              changed()
              backend.info().then(setInfo, (e) => setStatus(String(e)))
            }} />
          </SidePanel>
        )}
        {screens && (
          <ScreenFeed backend={backend} offline={offline} map={wantsMap(screens)} view={screensSetup.view} contacts={rows} spots={spots} markOf={markOf} tuned={tuned} radioBand={dialBand} home={info?.profile?.grid} own={info?.profile?.call} sources={readQslSources} report={setScreensProblem} />
        )}
        {rulesOpen === "screens" && (
          <SidePanel title="Other screens" wide onClose={() => setRulesOpen(null)}>
            <ScreensPanel backend={backend} setup={screensSetup} view={screens} problem={screensProblem} field={FIELD} onSetup={chooseScreens} onLook={lookAtScreens} />
          </SidePanel>
        )}
        {rulesOpen === "parks" && (
          <SidePanel title="Planned park visits" wide onClose={() => setRulesOpen(null)}>
            <PlannedParks backend={backend} />
          </SidePanel>
        )}
        {rulesOpen === "alerts" && (
          <SidePanel title="Spot alerts" wide onClose={() => setRulesOpen(null)}>
            <AlertsPanel
              backend={backend}
              script={script}
              onScript={onScript} settings={alerts} last={lastNotice} field={FIELD} fired={fired.current} onChange={(next) => {
              // Turning alerts on, or a kind of them, is not news about spots already here.
              quietUntil.current = Math.max(quietUntil.current, Date.now() + 500)
              if (!next.on) {
                fired.current.clear()
                setNotices([])
              }
              changeAlerts(next)
            }} />
          </SidePanel>
        )}
        {rulesOpen === "columns" && (
          <SidePanel title="Spot list columns" onClose={() => setRulesOpen(null)}>
            <ColumnsPanel layout={layout} field={FIELD} onChange={setLayout} />
          </SidePanel>
        )}
        {rulesOpen === "rules" && (
          <SidePanel title="Spot rules" wide onClose={() => setRulesOpen(null)}>
            <ScopedRules rules={rules} spot={spots[spotSel] ?? null} field={FIELD} onChange={(next) => {
              quietUntil.current = Math.max(quietUntil.current, Date.now() + 500)
              saveRules(localStorage, next)
              setRules(next)
            }} />
          </SidePanel>
        )}
        {post && (
          <SidePanel title="Post a public spot" onClose={() => setPost(null)}>
            <p className="mb-3 text-sm">{post.call} · {formatFrequency(post.hz)} MHz {post.cluster ? `via ${post.cluster}` : "· no cluster is connected"}</p>
            <label className="text-sm">Public comment (optional)
              <input className={cn(FIELD, "my-2 w-full")} maxLength={30} value={publicNote} onChange={e => setPublicNote(e.target.value)} />
            </label>
            {postError && <p role="alert" className="mb-2 text-sm text-amber">{postError}</p>}
            {!post.cluster && (
              <div className="flex flex-col gap-3 text-sm">
                <label>Keep it for{" "}
                  <select className={FIELD} value={waitMinutes} onChange={(e) => setWaitMinutes(Number(e.target.value))}>{WAIT_MINUTES.map((m) => <option key={m} value={m}>{m} minutes</option>)}</select>
                </label>
                <p className="text-xs text-muted">Nothing is sent now. Once a cluster is connected, press Send now on the entry line. After that time it is dropped, because a cluster would show it as new.</p>
                <Button className="self-start" onClick={() => {
                  const note = publicNote.trim()
                  if (!/^[ -~]*$/.test(note)) return setPostError("Use plain letters, digits and signs in a public comment")
                  keepWaiting(addWaiting(waitingSpots, { call: post.call, hz: post.hz, note }, waitMinutes, Date.now()))
                  setStatus(`The spot of ${post.call} waits for a cluster`)
                  if (post.park) {
                    spotted.current.add(post.park)
                    setParkSpot(null)
                  }
                  setPost(null)
                }}>Keep until connected</Button>
              </div>
            )}
            {post.cluster && <Button disabled={posting} onClick={async () => {
              setPosting(true)
              try {
                await backend.postSpot(post.session, post.call, post.hz, publicNote)
                setStatus(`Sent ${post.call} to the cluster. The cluster does not confirm that it was published.`)
                if (post.park) {
                  spotted.current.add(post.park)
                  setParkSpot(null)
                }
                setPost(null)
              } catch (e) {
                setPostError(String(e))
                setStatus(String(e))
              } finally {
                setPosting(false)
              }
            }}>Send public spot</Button>}
          </SidePanel>
        )}
        {keys && (
          <HelpPanel open={helpAt} onClose={() => setKeys(false)} backend={backend} keys={KEYS} bus={bus} offline={offline} known={known} />
        )}

        {about !== null && (
          <SidePanel title="Look up a call" onClose={() => setAbout(null)}>
            <LookUpPanel key={about} backend={backend} start={about} on={(lookup?.on.length ?? 0) > 0} />
          </SidePanel>
        )}

        {contactId !== null && (
          <SidePanel title="Contact" onClose={() => setContactId(null)}>
            <ContactPanel
              backend={backend}
              id={contactId}
              profile={info?.profile ?? null}
              lookup={(lookup?.on.length ?? 0) > 0}
              onSaved={(said) => {
                setStatus(said)
                changed()
              }}
              onDeleted={(row) => {
                setContactId(null)
                setUndo((u) => [...u, row.id])
                setStatus(deletedNote(row))
                changed()
              }}
            />
          </SidePanel>
        )}

        {seatOpen && (
          <SidePanel title="Change operator" onClose={() => setSeatOpen(false)}>
            <OperatorPanel backend={backend} info={info} onInfo={setInfo} pending={!!capture || hasEntry(line)} onChange={changeOperator} />
          </SidePanel>
        )}
        {qslOpen && (
          <SidePanel title="QSL cards" onClose={() => setQslOpen(false)}>
            <QslPanel
              backend={backend}
              rows={rows}
              station={info?.profile?.call ?? null}
              onContact={setContactId}
              onChanged={(said) => {
                setStatus(said)
                changed()
              }}
            />
          </SidePanel>
        )}

        {correcting && (
          <SidePanel title="Correct contacts" onClose={() => setCorrecting(false)}>
            <CorrectPanel
              backend={backend}
              rows={rows}
              searching={searching && !!query.trim()}
              lookup={(lookup?.on.length ?? 0) > 0}
              onChanged={(said) => {
                setStatus(said)
                changed()
              }}
              onDeleted={(row) => {
                setUndo((u) => [...u, row.id])
                setStatus(deletedNote(row))
                changed()
              }}
            />
          </SidePanel>
        )}

        {sharedOpen && (
          <SidePanel title="Shared log" onClose={() => setSharedOpen(false)}>
            <SharedPanel
              backend={backend}
              share={share}
              keyFile={keyFile}
              exchange={exchange}
              live={live}
              onKeyFile={keepKeyFile}
              onLook={() => liveNow.current()}
              onShare={(next) => {
                saveShare(localStorage, next)
                setShare(next)
              }}
              onExchange={() => exchangeNow.current()}
              onChanged={(said) => {
                setStatus(said)
                changed()
                exchangeNow.current()
              }}
            />
          </SidePanel>
        )}

        {contestOpen && (
          <SidePanel title="Contest" onClose={() => setContestOpen(false)}>
            <ContestPanel
              backend={backend}
              contest={contest}
              score={score}
              assistance={contest ? unassistedLine(unassisted) : ""}
              onPractice={backend.practice ? null : async (setup) => {
                if (!info?.profile) throw "Set your callsign in Settings first"
                await backend.startPractice(seedOf(info.profile, setup, localStorage, line.mode))
              }}
              board={scoreboard}
              call={info?.profile?.call ?? ""}
              onRun={(setup) => {
                runContest(setup)
                setContestOpen(false)
              }}
            />
          </SidePanel>
        )}

        {qtcOpen && contest?.definition?.qtc && (
          <SidePanel title="QTCs" onClose={() => setQtcOpen(false)}>
            <QtcPanel
              backend={backend}
              contest={contest}
              call={line.call.trim().toUpperCase()}
              freqHz={line.freqHz}
              mode={line.mode}
              field={FIELD}
              onSend={kindNow !== "cw" && kindNow !== "digital" ? null : (text) => {
                endCqs()
                void transmit({ key: "QTC", kind: kindNow, text, label: "QTC", wpm: kindNow === "cw" ? messages.cw.wpm : null, ...(kindNow === "digital" && { mode: sentMode(line.mode) }) })
              }}
              onStop={() => void backend.stopMessages(lastMessage.current?.id ?? null).catch((e) => setStatus(String(e)))}
              onSaid={(said) => {
                setStatus(said)
                changed()
              }}
            />
          </SidePanel>
        )}

        {activity && (
          <SidePanel title="Activity" wide onClose={() => setActivity(false)}>
            <ActivityPanel
              backend={backend}
              call={line.call.trim().toUpperCase()}
              station={info?.profile?.call ?? ""}
              reception={reception}
              onReception={(call) => {
                setReception(call)
                localStorage.setItem(RECEPTION_KEY, call)
              }}
              keeping={bus.historyOn}
              problem={bus.historyProblem}
              onContact={(id) => {
                setActivity(false)
                setContactId(id)
              }}
            />
          </SidePanel>
        )}

        {nearOpen && (
          <SidePanel title="Parks and summits near me" wide onClose={() => setNearOpen(false)}>
            <NearPanel backend={backend} field={cn(FIELD, "h-7")} grid={hereGrid} from={bus.gpsGrid ? "Where your GPS is" : "The grid of your profile"} myRef={line.myRef} onMyRef={(myRef) => setLine((now) => ({ ...now, myRef }))} />
          </SidePanel>
        )}

        {chancesOpen && (
          <SidePanel title="Best bands" wide onClose={() => setChancesOpen(false)}>
            <ChancesPanel backend={backend} field={cn(FIELD, "h-7")} call={line.call} />
          </SidePanel>
        )}

        {antennasOpen && (
          <SidePanel title="Antennas" wide onClose={() => setAntennasOpen(false)}>
            <AntennasPanel backend={backend} field={cn(FIELD, "h-7")} asks={!!reception && !offline} onChange={setAntenna} />
          </SidePanel>
        )}

        {outingsOpen && (
          <SidePanel title="Activations" wide onClose={() => setOutingsOpen(false)}>
            <label className="mb-3 flex flex-wrap items-center gap-2 text-sm">
              Field mode
              <select
                className={cn(FIELD, "h-7")}
                value={fieldMode}
                onChange={(e) => {
                  const next = e.target.value as FieldMode
                  localStorage.setItem(FIELD_KEY, next)
                  setFieldMode(next)
                }}
              >
                {FIELD_MODES.map(([mode, label]) => <option key={mode} value={mode}>{label}</option>)}
              </select>
              <span className="text-xs text-muted">{{ "": "", activate: "A contact without My ref is asked about once.", hunt: "Lists only stations at a park or summit not worked today, and asks once about a contact without Their ref." }[fieldMode]}</span>
            </label>
            <OutingsPanel
              backend={backend}
              field={cn(FIELD, "h-7")}
              goal={outingGoal}
              onGoal={(goal) => {
                localStorage.setItem(GOAL_KEY, JSON.stringify(goal))
                setOutingGoal(goal)
              }}
            />
          </SidePanel>
        )}

        {chaserOpen && (
          <SidePanel title="SOTA chaser file" wide onClose={() => setChaserOpen(false)}>
            <ChaserPanel backend={backend} field={cn(FIELD, "h-7")} />
          </SidePanel>
        )}

        {awards && (
          <SidePanel title="Awards" wide onClose={() => setAwards(false)}>
            <AwardsPanel
              countries={!!countryPath}
              backend={backend}
              logged={rows.length}
              onGoals={setGoals}
              onContact={(id) => {
                setAwards(false)
                setContactId(id)
              }}
              onQuery={(next) => {
                setAwards(false)
                setMapOpen(false)
                setSearching(true)
                setQuery(next)
              }}
            />
          </SidePanel>
        )}

        {toolsOpen && (
          <SidePanel title="Tools" onClose={() => setToolsOpen(false)}>
            <ul className="flex flex-col gap-3">
              {([
                ["Look up a callsign…", "Who a call belongs to, and when you worked them (Alt+L)", () => setAbout(callNow.current.trim().toUpperCase())],
                ["Log files and backup…", "Import, export and back up the log (Alt+F)", () => setFilesOpen(true)],
                ["Other logging programs…", "Exchange contacts with a program that runs beside this one", () => setProgramsOpen(true)],
                ["Voice recording…", "Record a phone contact, and play earlier ones", () => setVoiceOpen(true)],
                ["Best bands…", "Which band and hour worked best for a part of the world, from your own log", () => setChancesOpen(true)],
                ["Antennas…", "Say which antenna is in use, and compare them", () => setAntennasOpen(true)],
                ["Parks and summits near me…", "POTA, SOTA and WWFF references around a grid square", () => setNearOpen(true)],
                ["Activations…", "Your own outings to parks and summits, with their contacts", () => setOutingsOpen(true)],
                ["SOTA chaser file…", "Export the summits you worked from home, for the SOTA database", () => setChaserOpen(true)],
                ["Set up logbook…", "What is set up and what is not", () => setRulesOpen("setup")],
              ] as const).map(([name, about, open]) => (
                <li key={name} className="flex flex-col items-start gap-1">
                  <Button size="sm" variant="outline" onClick={() => { setToolsOpen(false); open() }}>{name}</Button>
                  <span className="text-xs text-muted">{about}</span>
                </li>
              ))}
            </ul>
          </SidePanel>
        )}

        {drawer && (
          <SidePanel title="Settings" onClose={() => setDrawer(false)} tabs={SETTINGS_TABS} tab={settingsTab} onTab={setSettingsTab}>
            {settingsTab === "station" && <>
              <SettingsGroup title="Station"><ProfileForm backend={backend} profile={info?.profile ?? null} gps={bus.gpsGrid ?? null} onSaved={setInfo} /></SettingsGroup>
              <SettingsGroup title="First steps">
                <p className="text-muted">A list of what is set up and what is not, with a way to each.</p>
                <Button size="sm" variant="outline" className="self-start" onClick={() => { setDrawer(false); setRulesOpen("setup") }}>Set up logbook…</Button>
              </SettingsGroup>
            </>}
            {settingsTab === "radio" && <>
              <SettingsGroup title="Radio">
                <p className="text-muted">
                  {!bus.connected
                    ? "Fathom Station is not running on this computer, so you type the frequency and mode yourself. Start it to have them filled in from the radio."
                    : bus.owner
                      ? `Connected through Fathom Station${bus.rig ? `: ${formatFrequency(bus.rig.freqHz)} MHz ${bus.rig.mode}${bus.rig.stale ? " (not responding)" : ""}` : ""}. Controlled by ${bus.owner}. FathomLogger reads the radio and never transmits.`
                      : "Fathom Station is running, but no radio is connected to it. Choose one on the Station page."}
                </p>
                <RadioPicker field={FIELD} look={backend.radiosLook} choose={backend.radiosChoose} />
              </SettingsGroup>
              <SettingsGroup title="Antennas and recordings">
                <div className="flex flex-wrap gap-2">
                  <Button size="sm" variant="outline" onClick={() => { setDrawer(false); setAntennasOpen(true) }}>Antennas…</Button>
                  <Button size="sm" variant="outline" onClick={() => { setDrawer(false); setVoiceOpen(true) }}>Voice recording…</Button>
                </div>
              </SettingsGroup>
            </>}
            {settingsTab === "spots" && <>
              <SettingsGroup title="Spots">
            <label className="flex items-center gap-2 text-sm">
              <input
                type="checkbox"
                role="switch"
                aria-checked={bus.spotsOn}
                checked={bus.spotsOn}
                onChange={(e) => {
                  localStorage.setItem(BUS_SPOTS_KEY, e.target.checked ? "on" : "off")
                  backend.setBusSpots(e.target.checked)
                }}
              />
              Spots from the other Fathom apps on this computer
            </label>
            <label className="flex items-center gap-2 text-sm">
              <input
                type="checkbox"
                role="switch"
                aria-checked={bus.historyOn}
                checked={bus.historyOn}
                onChange={(e) => {
                  localStorage.setItem(KEEP_HEARD_KEY, e.target.checked ? "on" : "off")
                  backend.setHistory(e.target.checked)
                }}
              />
              Keep a history of spots, messages, frequencies, equipment events and file transfers for 90 days, on this computer only
            </label>
            <label className="flex items-start gap-2 text-sm">
              <input
                type="checkbox"
                role="switch"
                className="mt-1"
                aria-checked={bus.parksOn === true}
                checked={bus.parksOn === true}
                onChange={(e) => {
                  localStorage.setItem(PARKS_KEY, e.target.checked ? "on" : "off")
                  backend.setParks(e.target.checked)
                }}
              />
              <span>Park activations, from the Parks on the Air (POTA) site<span className="block text-xs text-muted">Asks the site for its public lists every two minutes. Nothing about you is sent.</span></span>
            </label>
            <label className="flex items-start gap-2 text-sm">
              <input
                type="checkbox"
                role="switch"
                className="mt-1"
                aria-checked={bus.floraOn === true}
                checked={bus.floraOn === true}
                onChange={(e) => {
                  localStorage.setItem(FLORA_KEY, e.target.checked ? "on" : "off")
                  backend.setFlora(e.target.checked)
                }}
              />
              <span>Nature area activations, from the World Wide Flora and Fauna (WWFF) site<span className="block text-xs text-muted">Asks the site for its public list every two minutes. Nothing about you is sent.</span></span>
            </label>
            <label className="flex items-start gap-2 text-sm">
              <input
                type="checkbox"
                role="switch"
                className="mt-1"
                aria-checked={followPicks}
                checked={followPicks}
                onChange={(e) => {
                  localStorage.setItem(PICK_FOLLOW_KEY, e.target.checked ? "on" : "off")
                  setFollowPicks(e.target.checked)
                }}
              />
              <span>Fill in the station I select in another Fathom app<span className="block text-xs text-muted">Only while the entry line is empty. It never tunes, transmits or logs, and it is off in an unassisted contest entry.</span></span>
            </label>
              </SettingsGroup>
              <ClusterSettings backend={backend} links={bus.clusters ?? []} />
            </>}
            {settingsTab === "online" && <>
              <SyncSection backend={backend} own={info?.profile?.call ?? ""} logged={rows.length} onSaid={setStatus} />
              {lookup && <LookupSection backend={backend} settings={lookup} onSettings={setLookup} onSaid={setStatus} />}
              <ListsSection backend={backend} />
            </>}
            {settingsTab === "entry" && <>
            <TilesSection tiles={tiles} onChange={(next) => {
              saveTiles(localStorage, next)
              setTiles(next)
            }} />
            <MessagesSection
              messages={messages}
              onChange={(next) => {
                saveMessages(localStorage, next)
                setMessages(next)
              }}
            />
              <SettingsGroup title="Call files">
            <p className="text-xs text-muted">
              Files you choose yourself, used while you type a call. FathomCW reads the same MASTER.SCP format, so both apps can use one file.
            </p>
            {(
              [
                ["checkPartial", "Check partial (MASTER.SCP)", scpPath, callFiles.checkPartial],
                ["callHistory", "Call history", historyPath, callFiles.callHistory],
              ] as const
            ).map(([kind, label, path, count]) => (
              <div key={kind} className="flex items-center justify-between gap-2 text-sm">
                <span className="min-w-0">
                  {label}
                  <span className="block truncate text-xs text-muted" title={path ?? undefined}>
                    {fileNote(path, count)}
                  </span>
                </span>
                <span className="flex shrink-0 gap-1">
                  <Button size="sm" variant="outline" onClick={() => chooseFile(kind)}>
                    Choose…
                  </Button>
                  {path ? (
                    <Button size="sm" variant="ghost" onClick={() => forgetFile(kind)}>
                      Remove
                    </Button>
                  ) : null}
                </span>
              </div>
            ))}
            <div className="flex items-center justify-between gap-2 text-sm">
              <span className="min-w-0">
                Country file (cty.csv)
                <span className="block text-xs text-muted" title={countryPath ?? undefined}>
                  {countryFileNote(countryPath, countryFile)}
                </span>
              </span>
              <span className="flex shrink-0 gap-1">
                <Button size="sm" variant="outline" onClick={chooseCountries}>
                  Choose…
                </Button>
                {countryPath ? (
                  <Button size="sm" variant="ghost" onClick={forgetCountries}>
                    Remove
                  </Button>
                ) : null}
              </span>
            </div>
            <p className="text-xs text-muted">
              The country file gives the entity and zones of a call, marks new ones, and counts contacts that lack them. It never changes a
              saved contact. country-files.com publishes a current one.
            </p>
              </SettingsGroup>
            </>}
            {settingsTab === "files" && <>
              <SettingsGroup title="Import">
                <p className="text-muted">Contacts from another program come in as an ADIF file (.adi), which every logging program can export. Contest logs can also come as Cabrillo.</p>
                <div className="flex flex-wrap gap-2">
              <Button
                disabled={importing}
                size="sm"
                variant="outline"
                onClick={async () => {
                  setImporting(true)
                  try {
                    const said = await backend.importAdif(sayImporting)
                    if (said) setStatus(said)
                    refresh()
                  } catch (e) {
                    setStatus(String(e))
                  } finally {
                    setImporting(false)
                  }
                }}
              >
                Import ADIF…
              </Button>
              <Button
                disabled={importing}
                size="sm"
                variant="outline"
                onClick={async () => {
                  setImporting(true)
                  try {
                    const said = await backend.importCabrillo(digitalMode || null, sayImporting)
                    if (said) setStatus(said)
                    refresh()
                  } catch (e) {
                    setStatus(String(e))
                  } finally {
                    setImporting(false)
                  }
                }}
              >
                Import Cabrillo…
              </Button>
                </div>
            <label className="flex items-center gap-2 text-xs text-muted">
              Mode for digital contacts (DG) in Cabrillo
              <select aria-label="Mode for Cabrillo DG lines" className={cn(FIELD, "h-7 font-sans")} value={digitalMode} onChange={(e) => setDigitalMode(e.target.value)}>
                <option value="">Do not import</option>
                {["FT8", "FT4", "PSK", "OLIVIA", "MSK144"].map((m) => (
                  <option key={m}>{m}</option>
                ))}
              </select>
            </label>
              </SettingsGroup>
              <SettingsGroup title="Export">
                <p className="text-muted">Saves every contact as an ADIF file, for other programs and online logs.</p>
              <Button
                size="sm" className="self-start"
                variant="outline"
                onClick={async () => {
                  try {
                    const said = await backend.exportAdif()
                    if (said) setStatus(said)
                  } catch (e) {
                    setStatus(String(e))
                  }
                }}
              >
                Export ADIF…
              </Button>
              </SettingsGroup>
              <SettingsGroup title="Backup and other programs">
                <div className="flex flex-wrap gap-2">
                  <Button size="sm" variant="outline" title="Alt+F" onClick={() => { setDrawer(false); setFilesOpen(true) }}>Log files and backup…</Button>
                  <Button size="sm" variant="outline" onClick={() => { setDrawer(false); setProgramsOpen(true) }}>Other logging programs…</Button>
                </div>
                <p className="break-all text-xs text-muted">Logbook: {info?.path}</p>
              </SettingsGroup>
              <SettingsGroup title="Recently deleted">
            {deletedRows.length ? (
              <ul aria-label="Recently deleted" className="flex flex-col gap-1 text-sm">
                {deletedRows.slice(0, 20).map((r) => (
                  <li key={r.id} className="flex items-center justify-between gap-2">
                    <span className="font-mono">
                      {r.call} {r.date} {r.time} {r.band} {r.mode}
                    </span>
                    <Button size="sm" variant="outline" onClick={() => restore(r.id)}>
                      Restore
                    </Button>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="text-sm text-muted">Nothing was deleted. Deleted contacts can be restored here.</p>
            )}
              </SettingsGroup>
            </>}
            {settingsTab === "display" && <>
              <DisplaySettings
                theme={theme} units={units} zoom={zoom}
                onTheme={(name) => {
                  localStorage.setItem(THEME_KEY, name)
                  setTheme(applyTheme(name))
                }}
                onUnits={(next) => {
                  keepUnits(next)
                  setUnits(next)
                }}
              />
              <StationOffer ask={backend.stationIdentity} own={{ theme, units }} onUse={(take) => {
                if (take.theme) {
                  localStorage.setItem(THEME_KEY, take.theme)
                  setTheme(applyTheme(take.theme))
                }
                if (take.units) {
                  keepUnits(take.units)
                  setUnits(take.units)
                }
              }} />
              <SettingsGroup title="Window">
                <SettingsRow label="Panels and buttons" hint="Show panels side by side, and choose the buttons of the top bar.">
                  <Button size="sm" variant="outline" onClick={() => { setDrawer(false); setRulesOpen("arrange") }}>Layout…</Button>
                </SettingsRow>
                <SettingsRow label="TV or second screen" hint={<span className={cn(screensProblem && "text-amber")}>{screensProblem || screensLine(screens)}</span>}>
                  <Button size="sm" variant="outline" onClick={() => { setDrawer(false); setRulesOpen("screens") }}>Other screens…</Button>
                </SettingsRow>
              </SettingsGroup>
            </>}
            {settingsTab === "system" && <>
              <SettingsGroup title="Updates"><UpdatePanel {...backend.updates} /></SettingsGroup>
              <SettingsGroup title="Offline use">
              <label className="flex items-start gap-2 text-sm">
                <input type="checkbox" role="switch" className="mt-1" aria-checked={offline} checked={offline} onChange={(e) => backend.setOffline(e.target.checked).catch((error) => setStatus(String(error)))} />
                <span>Stay offline
                  <span className="block text-xs text-muted">Pauses sending to and fetching from logging services, callsign lookup, the DX cluster, park and WWFF spots, PSK Reporter, list downloads, phone alerts, the live scoreboard, new versions and NOAA. Your choices are kept, and contacts wait to be uploaded.</span>
                  <span className="block text-xs text-muted">The log, the map, awards, contests, your radio and a log shared on your own network keep working.</span>
                </span>
              </label>
              <Button size="sm" variant="outline" className="self-start" onClick={() => { setDrawer(false); setRulesOpen("ready") }}>Check this computer…</Button>
              <p className="mt-1 text-xs text-muted">Before a park or a field day: shows what works without internet on this computer and what is missing.</p>
              </SettingsGroup>
            </>}
          </SidePanel>
        )}
      </div>
      {/* Print views render here, so paper starts at the top of the first page. */}
      <div id="print-area" className="hidden print:block" />
    </UnitsContext>
  )
}


/**
 * The log as a grid. Arrow keys move the selected row while it has focus;
 * Enter or a double click opens it.
 */
function LogTable({ whole, onSetup, rows, sort, onSort, onOpen }: { /** Nothing is searched for. */ whole: boolean; onSetup: () => void; rows: Row[]; sort: Sort<LogColumn>; onSort: (next: Sort<LogColumn>) => void; onOpen: (id: number) => void }) {
  const [active, setActive] = useState(0)
  const onKey = (e: ReactKeyboardEvent<HTMLTableElement>) => {
    // Enter on a heading sorts. It does not open a contact.
    if (e.target !== e.currentTarget) return
    if (e.key === "Enter" && !e.ctrlKey && !e.metaKey && rows[active]) {
      e.preventDefault()
      onOpen(rows[active].id)
      return
    }
    const step: Record<string, number> = { ArrowDown: 1, ArrowUp: -1, PageDown: 10, PageUp: -10 }
    if (e.key in step) {
      e.preventDefault()
      setActive((i) => Math.max(0, Math.min(rows.length - 1, i + step[e.key])))
    } else if (e.key === "Home" || e.key === "End") {
      e.preventDefault()
      setActive(e.key === "Home" ? 0 : rows.length - 1)
    }
  }
  if (!rows.length) {
    if (!whole) return <p className="px-4 py-6 text-sm text-muted">No contact matches the search.</p>
    return (
      <div className="mx-auto my-6 h-fit w-[calc(100%-2rem)] max-w-xl overflow-auto rounded-xl border border-line bg-panel p-6 text-sm shadow-sm">
        <h2 className="mb-2 text-lg font-semibold">Log your first contact</h2>
        <p className="mb-4 text-muted">Enter a callsign above, check the frequency and mode, then press Enter to log the contact. Set up logbook shows what else can help.</p>
        <Button size="sm" variant="outline" onClick={onSetup}>Set up logbook…</Button>
      </div>
    )
  }
  return (
    <div className="min-h-0 flex-1 overflow-auto">
      <table
        role="grid"
        aria-label="Log"
        aria-activedescendant={`row-${rows[active]?.id}`}
        tabIndex={0}
        onKeyDown={onKey}
        className="w-full border-collapse text-sm"
      >
        <thead className="sticky top-0 bg-panel text-left text-xs text-muted">
          <tr>
            {LOG_COLUMNS.map(([by, title]) => <SortHead key={by} by={by} title={title} sort={sort} onSort={(next) => { onSort(next); setActive(0) }} className="px-3 py-1" />)}
          </tr>
        </thead>
        <tbody>
          {rows.map((r, i) => (
            <tr
              key={r.id}
              id={`row-${r.id}`}
              aria-selected={i === active}
              onClick={() => setActive(i)}
              onDoubleClick={() => onOpen(r.id)}
              className={cn("border-t border-line", i === active && "bg-wash")}
            >
              <td className="whitespace-nowrap px-3 py-1 font-mono">{r.date}</td>
              <td className="px-3 py-1 font-mono">{r.time}</td>
              <td className="whitespace-nowrap px-3 py-1 font-mono font-medium">{r.call}</td>
              <td className="px-3 py-1 font-mono">{r.band}</td>
              <td className="px-3 py-1 font-mono">{r.mode}</td>
              <td className="whitespace-nowrap px-3 py-1 font-mono">{evenMhz(r.mhz)}{r.satellite && <span className="ml-2 rounded border border-line px-1 text-xs">{r.satellite}</span>}</td>
              <td className="px-3 py-1 font-mono">{r.rstSent}</td>
              <td className="px-3 py-1 font-mono">{r.rstRcvd}</td>
              <td className="px-3 py-1 font-mono">{[r.exchangeSent, r.exchangeRcvd].filter(Boolean).join(" / ")}</td>
              <td className="whitespace-nowrap px-3 py-1 font-mono">{r.theirRef}</td>
              <td className="px-3 py-1 text-xs">{qslNames(r)}{r.wants?.length ? <span className="text-amber" title={`A confirmation would be your first for ${r.wants.join(", ")}`}>{qslNames(r) && " "}Wanted</span> : null}</td>
              <td className="px-3 py-1">{r.comment}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {rows.length >= LOG_SHOWN && <p className="px-3 py-2 text-xs text-muted">The first {LOG_SHOWN} that match, in this order. Search to see the others.</p>}
    </div>
  )
}

/** Who takes the seat, and what happens to a half-typed contact. */
function OperatorPanel({
  backend,
  info,
  onInfo,
  pending,
  onChange,
}: {
  backend: Backend
  info: Info | null
  onInfo: (info: Info) => void
  pending: boolean
  onChange: (call: string, pending: "park" | "discard") => Promise<void>
}) {
  const profile = info?.profile ?? null
  const [call, setCall] = useState("")
  const [totals, setTotals] = useState<OperatorTotal[]>([])
  const [positions, setPositions] = useState<OperatorTotal[]>([])
  const [shifts, setShifts] = useState<ShiftRow[]>([])
  const [helper, setHelper] = useState(info?.seat.helper ?? "")
  const [position, setPosition] = useState(info?.seat.position ?? "")
  const [error, setError] = useState("")
  const callRef = useRef<HTMLInputElement>(null)
  useEffect(() => {
    // The dialog takes focus when it opens; the call field takes it from there.
    const focus = setTimeout(() => callRef.current?.focus(), 0)
    Promise.all([backend.operators().then(setTotals), backend.positions().then(setPositions), backend.shifts().then(setShifts)]).catch((e) => setError(String(e)))
    return () => clearTimeout(focus)
  }, [backend])
  const change = (to: string, what: "park" | "discard") => onChange(to, what).catch((e) => setError(e instanceof Error ? e.message : String(e)))
  const sit = async () => {
    setError("")
    try {
      const saved = await backend.sit({ position: position.trim() || null, helper: helper.trim() || null })
      onInfo(saved)
      setPosition(saved.seat.position ?? "")
      setHelper(saved.seat.helper ?? "")
      setShifts(await backend.shifts())
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    }
  }
  return (
    <>
    <form
      onSubmit={(e) => {
        e.preventDefault()
        // An empty Enter must not quietly clear the operator.
        if (call.trim()) change(call, "park")
        else setError("Type a call, or choose one below")
      }}
    >
      <p className="mb-3 text-sm text-muted">
        Now {operatorName(profile?.operator)}. New contacts keep {profile?.call} as the station call and name the operator.
        {info?.seat.helper && ` ${info.seat.helper} stops typing when the operator changes.`}
        {pending && " The contact in the entry line will be set aside for the operator who started it."}
      </p>
      <div className="flex flex-wrap items-end gap-2">
        <label className="flex flex-col gap-1 text-xs text-muted">
          Operator call
          <input ref={callRef} name="operator-call" autoComplete="off" spellCheck={false} className={cn(FIELD, "w-36 uppercase")} value={call}
            onChange={(e) => setCall(e.target.value)} />
        </label>
        <Button type="submit">{pending ? "Set aside and change" : "Change"}</Button>
        {pending && (
          <Button type="button" variant="outline" disabled={!call.trim()} onClick={() => change(call, "discard")}>
            Discard and change
          </Button>
        )}
      </div>
    </form>
    <form className="mt-4" onSubmit={(e) => { e.preventDefault(); sit() }}>
      <div className="flex flex-wrap items-end gap-2">
        <label className="flex flex-col gap-1 text-xs text-muted">
          Radio position
          <input name="position" autoComplete="off" spellCheck={false} maxLength={16} placeholder="R01" className={cn(FIELD, "w-28 uppercase")} value={position} onChange={(e) => setPosition(e.target.value)} />
        </label>
        <label className="flex flex-col gap-1 text-xs text-muted">
          Typed by, if not the operator
          <input name="helper-call" autoComplete="off" spellCheck={false} className={cn(FIELD, "w-36 uppercase")} value={helper} onChange={(e) => setHelper(e.target.value)} />
        </label>
        <Button type="submit" variant="outline">Save</Button>
      </div>
      <p className="mt-2 text-xs text-muted">Each contact keeps its position, and who typed it when that is not who made it. Neither is sent to log services.</p>
    </form>
      {error && <p role="alert" className="mt-2 text-sm text-amber">{error}</p>}
      {totals.length > 0 && (
        <table className="mt-4 text-sm" aria-label="Contacts by operator">
          <thead className="text-left text-xs text-muted">
            <tr>
              <th className="pr-6 font-normal">Operator</th>
              <th className="pr-6 font-normal">Today (UTC)</th>
              <th className="pr-6 font-normal">All</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {totals.map((t) => (
              <tr key={t.call ?? ""}>
                <td className="pr-6 font-mono">{t.call ?? `${profile?.call ?? "Station"} (no operator)`}</td>
                <td className="pr-6 font-mono">{t.today}</td>
                <td className="pr-6 font-mono">{t.total}</td>
                <td>
                  {(t.call ?? "") !== (profile?.operator ?? "") && (
                    <Button type="button" size="sm" variant="ghost" onClick={() => change(t.call ?? "", "park")}>
                      Choose
                    </Button>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {positions.length > 0 && (
        <p className="mt-3 text-sm" aria-label="Contacts by position">
          {positions.map((p) => <span key={p.call} className="mr-4"><span className="font-mono">{p.call}</span> {p.today} today, {p.total} in all</span>)}
        </p>
      )}
      {shifts.length > 0 && (
        <details className="mt-3 text-sm">
          <summary className="cursor-pointer text-muted">Shifts at this computer</summary>
          <ul className="mt-1 space-y-1">
            {shifts.map((s) => <li key={`${s.startMs}${s.operator}${s.position}${s.helper}`}><span className="font-mono">{seatLabel(s.operator, s)}</span> <span className="text-muted">{shiftTimes(s.startMs, s.endMs, Date.now())}</span></li>)}
          </ul>
        </details>
      )}
    </>
  )
}

function ClusterSettings({ backend, links }: { backend: Backend; links: ClusterLink[] }) {
  const [endpoint, setEndpoint] = useState("")
  const [login, setLogin] = useState("")
  const [kind, setKind] = useState<ClusterLink["kind"]>("cluster")
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const several = links.filter((l) => l.kind === "cluster").length > 1
  return (
    <section className="mb-6 space-y-2 text-sm">
      <h4 className="font-medium">DX clusters and Reverse Beacon Network (RBN)</h4>
      {links.length > 0 && (
        <ul aria-label="Connected clusters" className="space-y-1">
          {links.map((l) => (
            <li key={l.session} className="flex flex-wrap items-center gap-2">
              <span className="break-all">{l.label}</span>
              <span className="text-xs text-muted">{l.kind === "rbn" ? "receive only" : l.posts ? "receives your spots" : "receive"}</span>
              {several && l.kind === "cluster" && !l.posts && <Button size="sm" variant="ghost" onClick={() => backend.postToCluster(l.session).catch((e) => setError(String(e)))}>Send my spots here</Button>}
              <Button size="sm" variant="outline" aria-label={`Disconnect ${l.label}`} onClick={() => backend.disconnectCluster(l.session)}>Disconnect</Button>
            </li>
          ))}
        </ul>
      )}
      <p className="text-xs text-muted">A DX cluster is a server where operators share stations they hear. Connecting sends your callsign unencrypted. Use servers that ask only for a callsign, up to six.</p>
      <select aria-label="Kind of connection" className={cn(FIELD, "w-full font-sans")} value={kind} onChange={(e) => setKind(e.target.value as ClusterLink["kind"])}>
        <option value="cluster">DX cluster</option>
        <option value="rbn">Reverse Beacon Network or another skimmer feed</option>
      </select>
      <input aria-label="Server address and port" className={cn(FIELD, "w-full")} placeholder="server.example:7300" value={endpoint} onChange={(e) => setEndpoint(e.target.value)} />
      <input aria-label="Callsign for the cluster" className={cn(FIELD, "w-full")} placeholder="Your callsign" value={login} onChange={(e) => setLogin(e.target.value)} />
      <Button size="sm" variant="outline" disabled={backend.preview || busy || !endpoint || !login} onClick={async () => {
        setBusy(true)
        setError("")
        try {
          await backend.connectCluster(endpoint, login, kind)
          setEndpoint("")
        } catch (e) { setError(String(e)) }
        finally { setBusy(false) }
      }}>{busy ? "Connecting…" : "Connect"}</Button>
      {error && <p role="alert">{error}</p>}
    </section>
  )
}

/** Today in UTC, as `2026-12-22`. */
const today = () => new Date().toISOString().slice(0, 10)

const CABRILLO_KEY = "fathomlogger.cabrillo"
const CATEGORY_OPERATORS = ["SINGLE-OP", "MULTI-OP", "CHECKLOG"]
const CATEGORY_BANDS = ["ALL", "160M", "80M", "40M", "20M", "15M", "10M", "6M", "4M", "2M", "222", "432", "902", "1.2G", "2.3G", "3.4G", "5.7G", "10G", "24G", "47G", "75G", "122G", "134G", "241G", "VHF-3-BAND", "VHF-FM-ONLY"]
const CATEGORY_POWERS = ["HIGH", "LOW", "QRP"]

/** Header lines with a fixed list of values. A sponsor names those it takes. */
const CABRILLO_PICKS: readonly (readonly [string, string, readonly string[]])[] = [
  ["CATEGORY-ASSISTED", "Assisted", ["NON-ASSISTED", "ASSISTED"]],
  ["CATEGORY-TRANSMITTER", "Transmitters", ["ONE", "TWO", "LIMITED", "UNLIMITED", "SWL"]],
  ["CATEGORY-STATION", "Station", ["FIXED", "MOBILE", "PORTABLE", "ROVER", "ROVER-LIMITED", "ROVER-UNLIMITED", "DISTRIBUTED", "EXPEDITION", "HQ", "SCHOOL", "EXPLORER"]],
  ["CATEGORY-OVERLAY", "Overlay", ["CLASSIC", "ROOKIE", "TB-WIRES", "YOUTH"]],
]
const CABRILLO_TEXTS: readonly (readonly [string, string])[] = [
  ["LOCATION", "Location, such as a section or DX"],
  ["CLUB", "Club, its full name"],
  ["NAME", "Name"],
  ["EMAIL", "Email"],
  ["ADDRESS", "Address"],
  ["ADDRESS-CITY", "City"],
  ["ADDRESS-STATE-PROVINCE", "State or province"],
  ["ADDRESS-POSTALCODE", "Postal code"],
  ["ADDRESS-COUNTRY", "Country"],
]

const EDI_KEY = "fathomlogger.edi"
/** The fields of an EDI file most sponsors ask for, and then the others. */
const EDI_ASKED: readonly (readonly [string, string])[] = [
  ["PSect", "Section, by the sponsor's own code"],
  ["SPowe", "Transmit power in watts, a number"],
  ["SAnte", "Antenna"],
  ["RHBBS", "Email"],
]
const EDI_MORE: readonly (readonly [string, string])[] = [
  ["RName", "Name of the responsible operator"],
  ["RCall", "Call of the responsible operator"],
  ["PClub", "Club, its call or name"],
  ["SAntH", "Antenna height above ground; above sea, in meters"],
  ["STXEq", "Transmitter"],
  ["SRXEq", "Receiver"],
  ["PAdr1", "Address of the station"],
  ["PAdr2", "Address of the station, second line"],
  ["RAdr1", "Address of the operator"],
  ["RAdr2", "Address of the operator, second line"],
  ["RPoCo", "Postal code"],
  ["RCity", "City"],
  ["RCoun", "Country"],
  ["RPhon", "Telephone"],
]

function readEdi(): EdiHeader {
  try {
    const kept = JSON.parse(localStorage.getItem(EDI_KEY) ?? "{}") as Partial<EdiHeader>
    return { fields: kept.fields ?? {}, remarks: kept.remarks ?? "" }
  } catch {
    return { fields: {}, remarks: "" }
  }
}

/** The EDI export, for the VHF contests whose sponsors take that file. */
function EdiExport({ backend, contest, onSaid }: { backend: Backend; contest: ContestSetup; onSaid: (said: { ok: boolean; text: string }) => void }) {
  const [header, setHeader] = useState<EdiHeader>(readEdi)
  const field = ([tag, text]: readonly [string, string]) => (
    <label key={tag} className="flex flex-col gap-1 text-xs text-muted">
      {text}
      <input name={`edi-${tag}`} className={cn(FIELD, "font-sans")} value={header.fields[tag] ?? ""} onChange={(e) => setHeader({ ...header, fields: { ...header.fields, [tag]: e.target.value } })} />
    </label>
  )
  const write = async () => {
    localStorage.setItem(EDI_KEY, JSON.stringify(header))
    try {
      const text = await backend.exportEdi(contest, header)
      if (text) onSaid({ ok: true, text })
    } catch (error) {
      onSaid({ ok: false, text: error instanceof Error ? error.message : String(error) })
    }
  }
  return (
    <section aria-label="EDI export" className="flex flex-col gap-2 border-t border-line pt-3">
      <h3 className="text-sm font-medium">EDI</h3>
      <p className="text-xs text-muted">This sponsor takes EDI files, one for each band. The score is that of the band.</p>
      <div className="grid grid-cols-2 gap-2">{EDI_ASKED.map(field)}</div>
      <details>
        <summary className="cursor-pointer text-xs text-muted">Name, club, equipment and address</summary>
        <div className="mt-2 grid grid-cols-2 gap-2">
          {EDI_MORE.map(field)}
          <label className="col-span-2 flex flex-col gap-1 text-xs text-muted">
            Remarks
            <textarea name="edi-remarks" className={cn(FIELD, "h-16 font-sans")} value={header.remarks} onChange={(e) => setHeader({ ...header, remarks: e.target.value })} />
          </label>
        </div>
      </details>
      <div className="flex items-center gap-2">
        <Button size="sm" variant="outline" onClick={write}>Export EDI…</Button>
        <span className="text-xs text-muted">The call and grid come from the station profile.</span>
      </div>
    </section>
  )
}

/** What the entrant claims: power, objectives and bonus points. */
function ClaimFields({ definition, claims, onClaims }: { definition: ContestDefinition; claims: Claims; onClaims: (next: Claims) => void }) {
  if (!definition.power.length && !definition.objectives.length && !definition.bonuses.length && !definition.stretch) return null
  const flip = (name: string, on: boolean) => onClaims({ ...claims, objectives: on ? [...claims.objectives, name] : claims.objectives.filter((o) => o !== name) })
  const count = (name: string, most: number, typed: number) => {
    const { [name]: _, ...rest } = claims.bonuses
    const times = Math.min(most, Math.max(0, Math.trunc(typed) || 0))
    onClaims({ ...claims, bonuses: times ? { ...rest, [name]: times } : rest })
  }
  return (
    <div className="col-span-2 flex flex-col gap-2 text-xs text-muted">
      {definition.stretch && (
        <label className="flex items-center gap-1">
          <input type="checkbox" checked={!!claims.stretch} onChange={(e) => onClaims({ ...claims, stretch: e.target.checked })} />
          {definition.stretch.name}: only {definition.stretch.hours} hours from your first contact count
        </label>
      )}
      {definition.power.length > 0 && (
        <label className="flex flex-col gap-1">
          Power, the highest used for any contact
          <select name="contest-power" className={cn(FIELD, "font-sans")} value={claims.power ?? ""} onChange={(e) => onClaims({ ...claims, power: e.target.value || null })}>
            <option value="">{definition.power.some((p) => p.multiplier) ? "Not claimed" : "Not claimed (× 1)"}</option>
            {definition.power.map((p) => <option key={p.name} value={p.name}>{p.name} ({p.multiplier ? `+${p.value} multipliers` : p.points ? `${p.points} points a contact` : `× ${p.value / (p.over ?? 1)}`})</option>)}
          </select>
        </label>
      )}
      {definition.objectives.length > 0 && (
        <details>
          <summary className="cursor-pointer">Objectives reached: {claims.objectives.length} of {definition.objectives.length}</summary>
          <div className="mt-1 grid grid-cols-2 gap-1">
            {definition.objectives.map((o) => (
              <label key={o.name} className="flex items-center gap-1">
                <input type="checkbox" checked={claims.objectives.includes(o.name)} onChange={(e) => flip(o.name, e.target.checked)} />
                {o.name} (+{o.value})
              </label>
            ))}
          </div>
        </details>
      )}
      {definition.bonuses.length > 0 && (
        <details>
          <summary className="cursor-pointer">{claimedBonus(definition.bonuses, claims)}</summary>
          <div className="mt-1 grid grid-cols-2 gap-1">
            {definition.bonuses.map((b) => (
              <label key={b.name} className="flex items-center gap-1">
                {b.most === 1
                  ? <input type="checkbox" checked={!!claims.bonuses[b.name]} onChange={(e) => count(b.name, 1, e.target.checked ? 1 : 0)} />
                  : <input type="number" min={0} max={b.most} className={cn(FIELD, "h-7 w-16")} value={claims.bonuses[b.name] ?? 0} onChange={(e) => count(b.name, b.most, Number(e.target.value))} />}
                {b.name} ({b.multiplier ? `+${b.value} multiplier` : b.value})
              </label>
            ))}
          </div>
        </details>
      )}
    </div>
  )
}

function readCabrillo(): CabrilloHeader {
  const fallback: CabrilloHeader = { categoryOperator: "SINGLE-OP", categoryBand: "ALL", categoryPower: "LOW", operators: null }
  try {
    return { ...fallback, ...(JSON.parse(localStorage.getItem(CABRILLO_KEY) ?? "{}") as Partial<CabrilloHeader>) }
  } catch {
    return fallback
  }
}

/**
 * Start, change or stop the contest the entry line logs into, and export it
 * as Cabrillo. The logbook scores the session: contacts carrying the contest
 * id as CONTEST_ID from the first day on.
 */
function ContestPanel({
  backend,
  contest,
  score,
  assistance,
  board,
  call,
  onPractice,
  onRun,
}: {
  board: BoardState
  /** The station's call. */
  call: string
  /** Opens the practice window. Null in one. */
  onPractice: ((setup: ContestSetup | null) => Promise<void>) | null
  backend: Backend
  contest: ContestSetup | null
  score: ContestView | null
  assistance: string
  onRun: (setup: ContestSetup | null) => void
}) {
  const today = new Date().toISOString().slice(0, 10)
  const [form, setForm] = useState({
    id: contest?.id ?? "",
    points: String(contest?.points ?? 1),
    multiplier: contest?.multiplier ?? ("none" as Multiplier),
    since: contest ? (contest.since ?? "") : today,
    offMinutes: contest?.offMinutes ? String(contest.offMinutes) : "",
    definition: contest?.definition ?? null,
    until: contest?.until ?? "",
    claims: contest?.claims ?? NO_CLAIMS,
    sentExchange: contest?.sentExchange ?? "",
    goal: contest?.goal ? String(contest.goal) : "",
  })
  const [builtins, setBuiltins] = useState<ContestDefinition[]>([])
  useEffect(() => {
    backend.builtinContests().then(setBuiltins, () => {})
  }, [backend])
  /** Take a definition, with the dates of its next running. */
  const take = (d: ContestDefinition) => {
    const when = nextRunning(d.dates, Date.now())
    const same = form.id.trim().toUpperCase() === d.id.toUpperCase()
    setForm({
      ...form, id: d.id, definition: d, offMinutes: d.offMinutes ? String(d.offMinutes) : "",
      ...(when ?? { until: "" }),
      ...(!same && { claims: NO_CLAIMS, sentExchange: "" }),
    })
  }
  const loadDefinition = () =>
    backend.loadContestDefinition().then(
      (d) => {
        if (!d) return
        take(d)
        setSaid({ ok: true, text: `Loaded ${d.name ?? d.id}` })
      },
      (e) => setSaid({ ok: false, text: String(e) }),
    )
  const ruled = form.definition !== null
  const [header, setHeader] = useState<CabrilloHeader>(readCabrillo)
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null)
  const label = "flex flex-col gap-1 text-xs text-muted"
  const setMore = (tag: string, value: string) => {
    setHeader({ ...header, more: { ...header.more, [tag]: value } })
    // The number of transmitters picks limits and how serial numbers count.
    if (tag === "CATEGORY-TRANSMITTER" && contest) onRun({ ...contest, transmitters: value || null })
    if (tag === "CATEGORY-OVERLAY" && contest) onRun({ ...contest, overlay: value || null })
    if (tag === "CATEGORY-STATION" && contest) onRun({ ...contest, station: value || null })
  }
  const limits = form.definition && bandLimitNote(form.definition, header.categoryOperator, header.more?.["CATEGORY-TRANSMITTER"])
  const pick = (name: Exclude<keyof CabrilloHeader, "more">, text: string, options: string[]) => (
    <label className={label}>
      {text}
      <select
        name={`cabrillo-${name}`}
        className={FIELD}
        value={header[name] ?? ""}
        onChange={(e) => {
          setHeader({ ...header, [name]: e.target.value })
          // The operator category picks the definition's band-change limits.
          if (name === "categoryOperator" && contest) onRun({ ...contest, category: e.target.value })
        }}
      >
        {options.map((o) => (
          <option key={o}>{o}</option>
        ))}
      </select>
    </label>
  )
  /** What the form says, or what is wrong with it. */
  const filled = (): ContestSetup | string => {
    const setup = setupFrom(form)
    return typeof setup === "string" ? setup : { ...setup, category: header.categoryOperator, transmitters: header.more?.["CATEGORY-TRANSMITTER"] || null, overlay: header.more?.["CATEGORY-OVERLAY"] || null, station: header.more?.["CATEGORY-STATION"] || null, transmitter: contest?.transmitter ?? null }
  }
  return (
    <div className="flex flex-col gap-4 text-sm">
      <form
        aria-label="Contest setup"
        className="grid grid-cols-2 gap-2"
        onSubmit={(e) => {
          e.preventDefault()
          const setup = filled()
          if (typeof setup === "string") setSaid({ ok: false, text: setup })
          else onRun(setup)
        }}
      >
        <label className={cn(label, "col-span-2")}>
          Contest
          <select
            name="contest-builtin"
            className={cn(FIELD, "font-sans")}
            value={builtins.find((d) => d.id === form.definition?.id && d.name === form.definition.name)?.name ?? ""}
            onChange={(e) => {
              const d = builtins.find((b) => b.name === e.target.value)
              if (d) take(d)
              else setForm({ ...form, definition: null, until: "" })
            }}
          >
            <option value="">Another contest, set up below</option>
            {[...builtins].sort((a, b) => (a.name ?? a.id).localeCompare(b.name ?? b.id)).map((d) => <option key={d.name} value={d.name ?? ""}>{d.name}</option>)}
          </select>
        </label>
        <label className={label}>
          Contest id (CONTEST_ID)
          <input
            name="contest-id"
            className={cn(FIELD, "uppercase")}
            placeholder="ARRL-SS-CW"
            value={form.id}
            onChange={(e) => setForm({ ...form, id: e.target.value })}
          />
        </label>
        <label className={label}>
          From (UTC day, or day and time)
          <input name="contest-since" className={FIELD} placeholder="YYYY-MM-DDTHH:MM" value={form.since} onChange={(e) => setForm({ ...form, since: e.target.value })} />
        </label>
        <label className={label}>
          Exchange sent with every contact
          <input name="contest-sent" className={cn(FIELD, "uppercase")} autoComplete="off" spellCheck={false}
            placeholder={form.definition?.exchange.join(", ") || "# serial, @ UTC time"}
            value={form.sentExchange} onChange={(e) => setForm({ ...form, sentExchange: e.target.value })} />
        </label>
        <label className={label}>
          Until (UTC)
          <input name="contest-until" className={FIELD} placeholder="no end" value={form.until} onChange={(e) => setForm({ ...form, until: e.target.value })} />
        </label>
        <label className={label}>
          Points per contact
          <input
            name="contest-points"
            inputMode="numeric"
            className={FIELD}
            disabled={ruled}
            value={form.points}
            onChange={(e) => setForm({ ...form, points: e.target.value })}
          />
        </label>
        <label className={label}>
          Multiplier
          <select
            name="contest-multiplier"
            className={FIELD}
            disabled={ruled}
            value={form.multiplier}
            onChange={(e) => setForm({ ...form, multiplier: e.target.value as Multiplier })}
          >
            {MULTIPLIERS.map(([m, text]) => (
              <option key={m} value={m}>
                {text}
              </option>
            ))}
          </select>
        </label>
        <label className={label}>
          Shortest off period, minutes
          <input
            name="contest-off"
            inputMode="numeric"
            className={FIELD}
            placeholder="none"
            value={form.offMinutes}
            onChange={(e) => setForm({ ...form, offMinutes: e.target.value })}
          />
        </label>
        <label className={label}>
          Goal, contacts by the end
          <input name="contest-goal" inputMode="numeric" className={FIELD} placeholder="none" value={form.goal} onChange={(e) => setForm({ ...form, goal: e.target.value })} />
        </label>
        {form.definition && <ClaimFields definition={form.definition} claims={form.claims} onClaims={(claims) => setForm({ ...form, claims })} />}
        <div className="col-span-2 flex flex-wrap items-center gap-2 text-xs">
          {form.definition ? (
            <>
              <span aria-label="Contest definition" className="font-mono text-muted">
                {definitionNote(form.definition)}
                {form.definition.rules && ` · ${form.definition.rules}`}
                {limits && ` · ${header.categoryOperator}: ${limits}`}
              </span>
              <Button type="button" size="sm" variant="outline" onClick={() => setForm({ ...form, definition: null })}>
                Remove definition
              </Button>
            </>
          ) : (
            <span className="text-muted">Or open the contest's rules from a definition file.</span>
          )}
          <Button type="button" size="sm" variant="outline" onClick={loadDefinition}>
            Open definition…
          </Button>
        </div>
        <div className="col-span-2 flex items-center gap-2">
          <Button type="submit" size="sm">
            {contest ? "Update" : "Start"}
          </Button>
          {contest && (
            <Button type="button" size="sm" variant="outline" onClick={() => onRun(null)}>
              Stop
            </Button>
          )}
          {onPractice && (
            <Button type="button" size="sm" variant="outline" disabled={!practiceModes(form.definition).length}
              title={practiceModes(form.definition).length ? "Practice contacts with simulated stations, in a separate window" : "Practice is in CW, phone, RTTY and PSK, and this contest counts none of them"}
              onClick={() => {
                // Without a contest the stations send a serial number.
                const setup = form.id.trim() ? filled() : null
                if (typeof setup === "string") return setSaid({ ok: false, text: setup })
                onPractice(setup).then(() => setSaid({ ok: true, text: "Practice opens in a separate window" }), (e) => setSaid({ ok: false, text: String(e) }))
              }}>
              Practice…
            </Button>
          )}
          {said && (
            <span role={said.ok ? "status" : "alert"} className={said.ok ? "text-muted" : undefined}>
              {said.text}
            </span>
          )}
        </div>
      </form>
      <p className="text-xs text-muted">
        Without a definition, a duplicate is the same call, band and mode anywhere in the contest. A state or grid multiplier is read from the
        received exchange when the contact has none. A DXCC multiplier uses the entity in the record, or the one
        your country file gives for the call.
      </p>
      {contest && score && (score.byBand?.length ?? 0) > 0 && (
        <section aria-label="Score by band" className="flex flex-col gap-2 border-t border-line pt-3">
          <h3 className="text-sm font-medium">Score by band</h3>
          <table className="w-full font-mono text-xs">
            <thead className="text-left text-muted">
              <tr>
                <th scope="col" className="font-medium">Band</th>
                {["Contacts", "Points", "Multipliers"].map((t) => <th key={t} scope="col" className="text-right font-medium">{t}</th>)}
              </tr>
            </thead>
            <tbody>
              {score.byBand!.map((b) => (
                <tr key={b.band}>
                  <td>{b.band ? b.band.toLowerCase() : "no band"}</td>
                  <td className="text-right">{b.qsos}</td>
                  <td className="text-right">{score.total < 0 ? "−" : ""}{b.points}</td>
                  <td className="text-right">{b.multipliers}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}
      {contest && score && score.rates.byHour.length > 0 && (
        <section aria-label="Rate by hour" className="flex flex-col gap-2 border-t border-line pt-3">
          <h3 className="text-sm font-medium">Rate</h3>
          <p className="font-mono text-xs text-muted">{rateLine(score.rates, score.onLimit)}</p>
          <table className="w-full font-mono text-xs">
            <thead className="text-left text-muted">
              <tr>
                <th scope="col" className="font-medium">
                  Hour (UTC)
                </th>
                <th scope="col" className="text-right font-medium">
                  Contacts
                </th>
              </tr>
            </thead>
            <tbody>
              {score.rates.byHour.map((h) => (
                <tr key={h.hour}>
                  <td>{h.hour}</td>
                  <td className="text-right">{h.qsos}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}
      {contest?.definition?.edi && <EdiExport backend={backend} contest={contest} onSaid={setSaid} />}
      {contest && (
        <section aria-label="Cabrillo export" className="flex flex-col gap-2 border-t border-line pt-3">
          <h3 className="text-sm font-medium">Cabrillo</h3>
          <p className="font-mono text-xs text-muted">{score ? scoreLine(contest.id, score, multiplied(contest)) : "Counting…"}</p>
          <div className="grid grid-cols-3 gap-2">
            {pick("categoryOperator", "Operator", CATEGORY_OPERATORS)}
            {pick("categoryBand", "Band", CATEGORY_BANDS)}
            {pick("categoryPower", "Power", CATEGORY_POWERS)}
          </div>
          {header.categoryOperator === "MULTI-OP" && (
            <label className={label}>
              This computer logs for transmitter
              <select
                name="contest-transmitter"
                className={FIELD}
                value={contest.transmitter ?? ""}
                onChange={(e) => onRun({ ...contest, transmitter: e.target.value === "" ? null : e.target.value === "1" ? 1 : 0 })}
              >
                <option value="">Not numbered</option>
                <option value="0">0, the first or the run station</option>
                <option value="1">1, the second or the multiplier station</option>
              </select>
            </label>
          )}
          {header.categoryOperator === "MULTI-OP" && (
            <label className={label}>
              Operators, space separated
              <input
                name="cabrillo-operators"
                className={cn(FIELD, "uppercase")}
                value={header.operators ?? ""}
                onChange={(e) => setHeader({ ...header, operators: e.target.value.toUpperCase() || null })}
              />
            </label>
          )}
          {assistance && <p className="text-xs text-muted">{assistance}</p>}
          <div className="grid grid-cols-3 gap-2">
            {CABRILLO_PICKS.map(([tag, text, options]) => (
              <label key={tag} className={label}>
                {text}
                <select className={FIELD} value={header.more?.[tag] ?? ""} onChange={(e) => setMore(tag, e.target.value)}>
                  <option value="">Not given</option>
                  {options.map((o) => <option key={o}>{o}</option>)}
                </select>
              </label>
            ))}
          </div>
          <details>
            <summary className="cursor-pointer text-xs text-muted">Location, club, name and address</summary>
            <div className="mt-2 grid grid-cols-2 gap-2">
              {CABRILLO_TEXTS.map(([tag, text]) => (
                <label key={tag} className={label}>
                  {text}
                  <input className={cn(FIELD, "font-sans")} value={header.more?.[tag] ?? ""} onChange={(e) => setMore(tag, e.target.value)} />
                </label>
              ))}
              <label className={cn(label, "col-span-2")}>
                Soapbox
                <textarea className={cn(FIELD, "h-16 font-sans")} value={header.more?.SOAPBOX ?? ""} onChange={(e) => setMore("SOAPBOX", e.target.value)} />
              </label>
            </div>
          </details>
          <div className="flex items-center gap-2">
            <Button
              size="sm"
              variant="outline"
              onClick={async () => {
                localStorage.setItem(CABRILLO_KEY, JSON.stringify(header))
                try {
                  const text = await backend.exportCabrillo(contest, header)
                  if (text) setSaid({ ok: true, text })
                } catch (error) {
                  setSaid({ ok: false, text: error instanceof Error ? error.message : String(error) })
                }
              }}
            >
              Export Cabrillo…
            </Button>
            <span className="text-xs text-muted">The call and grid come from the station profile.</span>
          </div>
        </section>
      )}
      {contest && !backend.practice && (
        <ScoreboardPart backend={backend} contest={contest} state={board} field={FIELD} call={call} name={contest.definition?.cabrillo ?? contest.id}
          onKeep={() => localStorage.setItem(CABRILLO_KEY, JSON.stringify(header))} />
      )}
    </div>
  )
}

const QSL_KEY = "fathomlogger.awards.qsl"
const QSL_SOURCES: readonly (readonly [QslSource, string])[] = [
  ["card", "Paper card"],
  ["lotw", "LoTW"],
  ["eqsl", "eQSL"],
]

/** The confirmation sources the operator counts, card and LoTW by default. */
function readQslSources(): QslSource[] {
  const saved = (localStorage.getItem(QSL_KEY) ?? "card,lotw").split(",")
  return QSL_SOURCES.map(([s]) => s).filter((s) => saved.includes(s))
}

const AWARD_VIEW_KEY = "fathomlogger.awards.view"
type AwardView = "scorecard" | "total" | "band" | "mode" | "needed" | "goals" | "marathon"
const AWARD_VIEWS: readonly (readonly [AwardView, string])[] = [
  ["total", "All bands and modes"],
  ["scorecard", "Scorecard"],
  ["band", "By band"],
  ["mode", "By mode"],
  ["needed", "Needed"],
  ["goals", "Goals"],
  ["marathon", "DX Marathon"],
]

function readAwardView(): AwardView {
  const saved = localStorage.getItem(AWARD_VIEW_KEY)
  return AWARD_VIEWS.some(([v]) => v === saved) ? (saved as AwardView) : "total"
}

const CELL = "pr-6"

/** `worked / confirmed`, with `· N granted` when a credit report granted any, or worked alone where QSLs do not apply. */
function workedConfirmed(worked: number, confirmed: number | null, granted: number | null = null): string {
  const base = confirmed === null ? String(worked) : `${worked} / ${confirmed}`
  return granted ? `${base} · ${granted} granted` : base
}

/**
 * Worked and confirmed counts from the whole log, per band or per mode group.
 * A slot is confirmed when any contact for it was confirmed by a source the
 * operator counts. VUCC is counted band by band from 6 m up.
 */
/** Choose which contacts count, and show the ones that do not. */
function CountedRule({ backend, logged, onCounted, onContact }: { backend: Backend; logged: number; onCounted: () => void; onContact: (id: number) => void }) {
  const [counted, setCounted] = useState(() => readCounted(localStorage))
  const [view, setView] = useState<CountedView | null>(null)
  const [problem, setProblem] = useState("")
  useEffect(() => {
    let live = true
    backend.setCounted(counted).then(
      (next) => {
        if (!live) return
        saveCounted(localStorage, counted)
        setProblem("")
        setView(next)
        onCounted()
      },
      (e) => live && setProblem(`${e}. The last rule that worked still counts.`),
    )
    return () => { live = false }
  }, [backend, counted, logged, onCounted])
  const text = countedText(counted)
  return (
    <details className="rounded border border-line px-2 py-1">
      <summary className="cursor-pointer">{text ? `Counting only contacts ${text}` : "Counting every contact"}{view && view.excluded > 0 ? `. ${view.excluded} of ${view.total} left out` : ""}</summary>
      <div className="mt-2 flex flex-wrap items-end gap-3 text-xs text-muted">
        <label className="flex flex-col gap-1">Station call
          <input className={cn(FIELD, "h-7 w-32 uppercase")} list="counted-stations" autoComplete="off" spellCheck={false} value={counted.station} onChange={(e) => setCounted({ ...counted, station: e.target.value })} />
        </label>
        <label className="flex flex-col gap-1">My grid starts with
          <input className={cn(FIELD, "h-7 w-28 uppercase")} list="counted-grids" autoComplete="off" spellCheck={false} maxLength={6} value={counted.grid} onChange={(e) => setCounted({ ...counted, grid: e.target.value })} />
        </label>
        <label className="flex flex-col gap-1">From this UTC time on
          <input type="datetime-local" className={cn(FIELD, "h-7")} value={counted.since} onChange={(e) => setCounted({ ...counted, since: e.target.value })} />
        </label>
        <label className="flex flex-col gap-1">A station's place comes from
          <select className={cn(FIELD, "h-7 font-sans")} value={counted.place} onChange={(e) => setCounted({ ...counted, place: e.target.value as PlaceFrom })}>
            {PLACES.map(([place, name]) => <option key={place} value={place}>{name}</option>)}
          </select>
        </label>
        <Button size="sm" variant="ghost" disabled={!text} onClick={() => setCounted({ ...ALL_COUNT, place: counted.place })}>Count every contact</Button>
        <datalist id="counted-stations">{view?.stations.map((s) => <option key={s} value={s} />)}</datalist>
        <datalist id="counted-grids">{view?.grids.map((g) => <option key={g} value={g} />)}</datalist>
      </div>
      {problem && <p role="alert" className="mt-1 text-amber">{problem}</p>}
      {view && view.excluded > 0 && (
        <>
          <ul aria-label="Contacts left out" className="mt-2 max-h-40 overflow-auto">
            {view.rows.map(({ row, why }) => (
              <li key={row.id}>
                <button type="button" className="font-mono underline" onClick={() => onContact(row.id)}>{row.call}</button>{" "}
                <span className="font-mono">{row.date} {row.time} {row.band} {row.mode}</span> <span className="text-xs text-muted">{why}</span>
              </li>
            ))}
          </ul>
          {view.rows.length < view.excluded && <p className="text-xs text-muted">The first {view.rows.length} of {view.excluded}.</p>}
        </>
      )}
      <p className="my-1 text-xs text-muted">This decides awards, the scorecard, the marathon and which spots are needed. The log and contests stay as they are.</p>
    </details>
  )
}

function AwardsPanel({ backend, countries, logged: saved, onContact, onQuery, onGoals }: { /** Whether a country file is chosen. */ countries: boolean; onGoals: (goals: Goal[]) => void; backend: Backend; logged: number; onContact: (id: number) => void; onQuery: (query: string) => void }) {
  // Goes up when something else counts, so every view asks again.
  const [logged, setLogged] = useState(0)
  const onCounted = useCallback(() => setLogged((n) => n + 1), [])
  const [sources, setSources] = useState<QslSource[]>(readQslSources)
  const [view, setView] = useState<AwardView>(readAwardView)
  const [board, setBoard] = useState<AwardBoard | null>(null)
  const [years, setYears] = useState<MarathonYear[] | null>(null)
  const [problem, setProblem] = useState<string | null>(null)
  useEffect(() => {
    if (view !== "marathon") return
    let live = true
    backend.marathon().then(
      (y) => live && setYears(y),
      (e) => live && setProblem(String(e)),
    )
    return () => {
      live = false
    }
  }, [backend, view, logged])
  useEffect(() => {
    let live = true
    backend.awards(sources).then(
      (b) => live && setBoard(b),
      (e) => live && setProblem(String(e)),
    )
    return () => {
      live = false
    }
  }, [backend, sources, logged])
  const toggle = (source: QslSource, on: boolean) => {
    const next = QSL_SOURCES.map(([s]) => s).filter((s) => (s === source ? on : sources.includes(s)))
    localStorage.setItem(QSL_KEY, next.join(","))
    setSources(next)
  }
  const choose = (next: AwardView) => {
    localStorage.setItem(AWARD_VIEW_KEY, next)
    setView(next)
  }
  return (
    <div className="flex flex-col gap-3 text-sm">
      <CountedRule backend={backend} logged={saved} onCounted={onCounted} onContact={onContact} />
      <fieldset className="flex flex-wrap gap-3">
        <legend className="mb-1 text-xs text-muted">Count confirmations from</legend>
        {QSL_SOURCES.map(([source, label]) => (
          <label key={source} className="flex items-center gap-1">
            <input type="checkbox" checked={sources.includes(source)} onChange={(e) => toggle(source, e.target.checked)} />
            {label}
          </label>
        ))}
      </fieldset>
      <fieldset className="flex flex-wrap gap-3">
        <legend className="mb-1 text-xs text-muted">Show</legend>
        {AWARD_VIEWS.map(([v, label]) => (
          <label key={v} className="flex items-center gap-1">
            <input type="radio" name="award-view" checked={view === v} onChange={() => choose(v)} />
            {label}
          </label>
        ))}
      </fieldset>
      {problem ? <p role="alert">{problem}</p> : null}
      {view === "scorecard" ? (
        <Scorecard backend={backend} sources={sources} logged={logged} report={setProblem} onContact={onContact} />
      ) : view === "marathon" ? (
        <MarathonTable years={years} />
      ) : view === "goals" ? (
        <GoalsPanel backend={backend} sources={sources} logged={logged} field={FIELD} onGoals={onGoals} report={setProblem} />
      ) : view === "needed" ? (
        <SlotList backend={backend} sources={sources} logged={logged} report={setProblem} onQuery={onQuery} />
      ) : !board ? (
        <p className="text-muted">Counting…</p>
      ) : view === "total" ? (
        <>
          <AwardTable label="Award progress" rows={board.rows} />
          <h3 className="mt-2 text-xs font-medium text-muted">VUCC, 6 m and up</h3>
          {board.vucc.length ? (
            <AwardTable label="VUCC by band" rows={board.vucc} first="Band" />
          ) : (
            <p className="text-muted">No contacts with a grid on 6 m and up yet.</p>
          )}
        </>
      ) : (
        <SplitTable
          label={view === "band" ? "Awards by band" : "Awards by mode"}
          split={view === "band" ? board.byBand : board.byMode}
          empty={view === "band" ? "No contacts with a band yet." : "No contacts with a mode yet."}
        />
      )}
      {!countries && saved > 0 && view !== "scorecard" && view !== "goals" ? (
        <p className="text-xs text-amber">
          No country file is chosen, so entities and zones count only for contacts whose record names them. Choose one under Settings.
        </p>
      ) : null}
      {board && board.fromCalls > 0 && view !== "scorecard" ? (
        <p className="text-xs text-muted">
          The entity or zone of {board.fromCalls} {board.fromCalls === 1 ? "contact" : "contacts"} came from the call and your country file, not
          the record. The file describes today's countries, and a US call can be used outside its call area, so check these before you apply for an
          award.
        </p>
      ) : null}
      <p className="text-xs text-muted">
        {view === "scorecard"
          ? "Distances run between the middles of both grids, and only for contacts that have your grid and theirs. With four-character grids they can be off by 100 km or more."
          : view === "goals"
          ? "A band counts only the contacts confirmed on that band."
          : view === "needed"
          ? "C is confirmed and W is worked but not confirmed, on that band."
          : view === "marathon"
          ? "The score is countries + CQ zones worked in a UTC year, on 160 to 6 m. Satellite, repeater, /MM and /AM contacts do not count. The rules have no image class, so image contacts count in all modes only. Contacts from more than one location count together here unless you choose a grid above, but not in an entry."
          : view === "total"
          ? "Grids count every band. VUCC counts each band from 6 m up on its own, and satellite contacts (PROP_MODE SAT) only toward the satellite award. Granted is credit a sponsor's report gave (CREDIT_GRANTED); import the report as ADIF. POTA credit comes from log uploads, so parks show worked only."
          : "Each cell is worked / confirmed, plus any granted by a credit report. A confirmation counts only on the band or mode it was made on. POTA shows worked only."}
      </p>
    </div>
  )
}

/** The most rows of an award drawn at once. */
const SLOTS_SHOWN = 500

function SlotList({ backend, sources, logged, report, onQuery }: { backend: Backend; sources: QslSource[]; logged: number; report: (problem: string) => void; onQuery: (query: string) => void }) {
  const [award, setAward] = useState<SlotAward>("dxcc")
  const [show, setShow] = useState<SlotFilter>("needed")
  const [list, setList] = useState<AwardSlots | null>(null)
  useEffect(() => {
    let live = true
    setList(null)
    backend.awardSlots(award, sources).then(
      (l) => live && setList(l),
      (e) => live && report(String(e)),
    )
    return () => {
      live = false
    }
  }, [backend, award, sources, logged, report])
  const [find, setFind] = useState("")
  const [sort, setSort] = useState<Sort<string>>(null)
  const rows = !list ? [] : sortRows(slotsNamed(slotsShown(list.slots, show), find), sort, (s, by) => {
    if (by === "name") return s.name
    if (by === "status") return slotStatus(s)
    const cell = s.cells[list.bands.indexOf(by)]
    return cell === true ? "C" : cell === false ? "W" : ""
  })
  return (
    <>
      <div className="flex flex-wrap gap-3">
        <label className="flex items-center gap-2">
          Award
          <select className={FIELD} value={award} onChange={(e) => {
              const next = e.target.value as SlotAward
              setAward(next)
              // Only what was worked is known for these.
              if (onlyWorked(next)) setShow("all")
            }}>
            {SLOT_AWARDS.map(([id, label]) => (
              <option key={id} value={id}>
                {label}
              </option>
            ))}
          </select>
        </label>
        <label className="flex items-center gap-2">
          List
          <select className={FIELD} value={show} onChange={(e) => setShow(e.target.value as SlotFilter)}>
            {SLOT_FILTERS.map(([id, label]) => (
              <option key={id} value={id}>
                {label}
              </option>
            ))}
          </select>
        </label>
        <label className="flex items-center gap-2">
          Find
          <input className={cn(FIELD, "w-32")} value={find} onChange={(e) => setFind(e.target.value)} />
        </label>
      </div>
      {!list ? (
        <p className="text-muted">Counting…</p>
      ) : (
        <>
          {!list.complete ? (
            <p>{partialNote(award)}</p>
          ) : null}
          <p role="status" className="text-muted">
            {rows.length} of {list.slots.length}{rows.length > SLOTS_SHOWN && `. The first ${SLOTS_SHOWN} are listed. Find narrows them.`}
          </p>
          {rows.length ? (
            <div className="max-h-96 overflow-auto">
              <table aria-label="Award list" className="tabular-nums whitespace-nowrap">
                <thead className="sticky top-0 bg-panel text-left text-xs text-muted">
                  <tr>
                    {[["name", "Name"], ["status", "Status"], ...list.bands.map((b) => [b, b])].map(([by, title]) => (
                      <SortHead key={by} by={by} title={title} sort={sort} onSort={setSort} className={CELL} />
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {rows.slice(0, SLOTS_SHOWN).map((s) => (
                    <tr key={s.key} className="border-t border-line">
                      <th scope="row" className={`py-1 ${CELL} text-left font-normal`}>
                        {award === "dxcc" && <Flag entity={s.name.slice(s.name.indexOf(" ") + 1)} />}
                        {slotQuery(award, s)
                          ? <button type="button" title="Show these contacts in the log" className="underline" onClick={() => onQuery(slotQuery(award, s)!)}>{s.name}</button>
                          : s.name}
                      </th>
                      <td className={CELL}>{slotStatus(s)}</td>
                      {s.cells.map((c, i) => (
                        <td key={list.bands[i]} className={CELL}>
                          {c === null ? "" : <abbr title={c ? "Confirmed" : "Worked, not confirmed"}>{c ? "C" : "W"}</abbr>}
                        </td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : null}
          <p className="text-xs text-muted">{sourceNote(award)}</p>
        </>
      )}
    </>
  )
}

function MarathonTable({ years }: { years: MarathonYear[] | null }) {
  if (!years) return <p className="text-muted">Counting…</p>
  if (!years.length) return <p className="text-muted">The preview has no entities or zones to count.</p>
  return (
    <div className="overflow-x-auto">
      <table aria-label="CQ DX Marathon" className="tabular-nums whitespace-nowrap">
        <thead className="text-left text-xs text-muted">
          <tr>
            <th scope="col" className={`${CELL} font-medium`}>
              Modes
            </th>
            {years.map((y) => (
              <th key={y.year} scope="col" className={`${CELL} font-medium`}>
                {y.year}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {years[0].scores.map(({ name }, i) => (
            <tr key={name} className="border-t border-line">
              <th scope="row" className={`py-1 ${CELL} text-left font-normal`}>
                {name}
              </th>
              {years.map(({ year, scores }) => (
                <td key={year} className={CELL} title={`${scores[i].countries} countries, ${scores[i].zones} zones`}>
                  {scores[i].score}
                  <span className="block text-xs text-muted">
                    {scores[i].countries} + {scores[i].zones}
                  </span>
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

function AwardTable({ label, rows, first = "Award" }: { label: string; rows: AwardRow[]; first?: string }) {
  return (
    <table aria-label={label} className="tabular-nums">
      <thead className="text-left text-xs text-muted">
        <tr>
          {[first, "Worked", "Confirmed", "Granted", "Required"].map((h) => (
            <th key={h} scope="col" className={`${CELL} font-medium`}>
              {h}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {rows.map((r) => (
          <tr key={r.name} className="border-t border-line">
            <th scope="row" className={`py-1 ${CELL} text-left font-normal`}>
              {r.name}
            </th>
            <td className={CELL}>{r.worked}</td>
            <td className={CELL}>{r.confirmed ?? "n/a"}</td>
            <td className={CELL}>{r.granted ?? "n/a"}</td>
            <td className={CELL}>{r.total ?? ""}</td>
          </tr>
        ))}
      </tbody>
    </table>
  )
}

function SplitTable({ label, split, empty }: { label: string; split: AwardSplit; empty: string }) {
  if (!split.columns.length) return <p className="text-muted">{empty}</p>
  return (
    <div className="overflow-x-auto">
      <table aria-label={label} className="tabular-nums whitespace-nowrap">
        <thead className="text-left text-xs text-muted">
          <tr>
            <th scope="col" className={`${CELL} font-medium`}>
              Award
            </th>
            {split.columns.map((c) => (
              <th key={c} scope="col" className={`${CELL} font-medium`}>
                {c}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {split.rows.map((r) => (
            <tr key={r.name} className="border-t border-line">
              <th scope="row" className={`py-1 ${CELL} text-left font-normal`}>
                {r.name}
              </th>
              {r.cells.map((c, i) => (
                <td key={split.columns[i]} className={CELL}>
                  {workedConfirmed(c.worked, c.confirmed, c.granted)}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

/**
 * The station profile in the settings drawer. Saving checks every value in
 * the logbook first; a refused value leaves the stored profile as it was.
 * Contacts already logged keep the profile they were signed with.
 */
/** One line for a text that no key has. It stays open for the next one. */
function TypedText({ onSend, onStop, onClose }: { onSend: (text: string) => Promise<boolean>; onStop: () => boolean; onClose: () => void }) {
  const [text, setText] = useState("")
  const send = () => void onSend(text).then((sent) => sent && setText(""))
  return (
    <div className="mt-1 flex items-center gap-2 text-xs text-muted">
      <label className="flex flex-1 items-center gap-2">
        Text to send
        <input
          autoFocus
          aria-label="Text to send"
          className={cn(FIELD, "min-w-0 flex-1 uppercase")}
          maxLength={200}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.ctrlKey && !e.metaKey) {
              e.preventDefault()
              if (!e.repeat && text.trim()) send()
            } else if (e.key === "Escape") {
              e.preventDefault()
              e.stopPropagation()
              if (!onStop()) onClose()
            }
          }}
        />
      </label>
      <Button size="sm" variant="outline" disabled={!text.trim()} onClick={send}>Send</Button>
      <Button size="sm" variant="ghost" onClick={onClose}>Close</Button>
    </div>
  )
}

/**
 * The function-key messages, a set each for CW, phone and digital modes. The
 * text is a template filled from the entry line; a voice message names the
 * recordings the sending app plays. Saved as they are typed.
 */
function MessagesSection({ messages, onChange }: { messages: Messages; onChange: (next: Messages) => void }) {
  const [kind, setKind] = useState<MessageKind>("cw")
  // Remounts the speed field after a reset, which it does not otherwise follow.
  const [resets, setResets] = useState(0)
  const [searching, setSearching] = useState(false)
  const set = messages[kind]
  const which = searching ? "search" : "keys"
  const put = (next: Partial<typeof set>) => onChange({ ...messages, [kind]: { ...set, ...next } })
  return (
    <SettingsGroup title="Messages">
      <p className="mb-2 text-xs text-muted">
        F1 to F8 send these on the air, through Fathom Station. Transmitting must be allowed there, or in the app that sends. They can use{" "}
        <span className="font-mono">{"{MYCALL} {CALL} {RST} {EXCH}"}</span>.{" "}
        {kind === "voice" ? <>For voice, enter the names of recordings with a space between them, such as <span className="font-mono">{"exchange {EXCH}"}</span>. A field is spoken from your recordings of the digits and letters. Make them in Voice recording, under Tools.</>
          : kind === "digital" ? "FathomDigital sends these in RTTY, PSK and other typed modes, while “Allow remote transmitting” is on there."
          : "FathomCW sends these."} Esc stops a message.
      </p>
      <div role="group" aria-label="Message set" className="mb-2 flex gap-2">
        {(["cw", "voice", "digital"] as const).map((k) => (
          <Button key={k} size="sm" aria-pressed={kind === k} variant={kind === k ? "default" : "outline"} onClick={() => setKind(k)}>
            {KIND_NAMES[k]}
          </Button>
        ))}
        <label className="flex items-center gap-1 text-xs">
          <input type="checkbox" checked={searching} onChange={(e) => setSearching(e.target.checked)} />
          Messages for Search, in contest mode
        </label>
      </div>
      <ul className="mb-2 flex flex-col gap-1">
        {set[which].map((k, i) => (
          <li key={k.key} className="flex items-center gap-2">
            <span className="w-6 font-mono text-xs text-amber">{k.key}</span>
            <input
              aria-label={`${k.key} label`}
              className={cn(FIELD, "w-24 font-sans")}
              value={k.label}
              onChange={(e) => put({ [which]: set[which].map((x, j) => (j === i ? { ...x, label: e.target.value } : x)) })}
            />
            <input
              aria-label={`${k.key} ${kind === "voice" ? "recording" : "text"}`}
              className={cn(FIELD, "min-w-0 flex-1")}
              value={k.text}
              onChange={(e) => put({ [which]: set[which].map((x, j) => (j === i ? { ...x, text: e.target.value } : x)) })}
            />
          </li>
        ))}
      </ul>
      <div className="flex flex-wrap items-center gap-3 text-sm">
        {kind === "cw" && (
          <>
            <label className="flex items-center gap-2">
              Speed, WPM
              <input
                key={resets}
                aria-label="CW speed in wpm"
                inputMode="numeric"
                placeholder="Default"
                className={cn(FIELD, "w-20")}
                defaultValue={set.wpm ?? ""}
                onChange={(e) => {
                  const wpm = Number(e.target.value)
                  put({ wpm: e.target.value.trim() && Number.isInteger(wpm) && wpm >= 5 && wpm <= 60 ? wpm : null })
                }}
              />
            </label>
            <label className="flex items-center gap-2">
              <input type="checkbox" checked={set.cut} onChange={(e) => put({ cut: e.target.checked })} />
              Cut numbers (send 5NN for 599 and T for 0)
            </label>
            <label className="flex items-center gap-2">
              <input type="checkbox" checked={set.follow} onChange={(e) => put({ follow: e.target.checked })} />
              Keep correcting the call while its message is sent
            </label>
          </>
        )}
        <Button
          size="sm"
          variant="ghost"
          onClick={() => {
            onChange({ ...messages, [kind]: DEFAULT_MESSAGES[kind] })
            setResets((n) => n + 1)
          }}
        >
          Reset {kind === "voice" ? "voice" : KIND_NAMES[kind]} messages
        </Button>
      </div>
    </SettingsGroup>
  )
}

/**
 * One switch per upload target, all off until the operator turns one on.
 * Contacts saved while a target is on wait in the queue, and a corrected
 * contact is queued again. The uploaders come with Phase 5's transports.
 */
function SyncSection({ backend, logged, own, onSaid }: { backend: Backend; logged: number; own: string; onSaid: (text: string) => void }) {
  const [targets, setTargets] = useState<TargetView[]>([])
  const [auto, setAuto] = useState<AutoSend[]>([])
  // Contacts can go out by themselves while this is open.
  useEffect(() => {
    const read = () => {
      backend.syncStatus().then(setTargets, (e) => onSaid(String(e)))
      backend.autoSend().then(setAuto, (e) => onSaid(String(e)))
    }
    read()
    const every = setInterval(read, 15_000)
    return () => clearInterval(every)
  }, [backend, logged, onSaid])
  const status = () => {
    backend.autoSend().then(setAuto, () => {})
    return run(backend.syncStatus())
  }
  const run = (work: Promise<TargetView[]>) => work.then(setTargets, (e) => onSaid(String(e)))
  const queue = (target: SyncTarget) =>
    backend.queueEarlier(target).then(
      (said) => {
        onSaid(said)
        return run(backend.syncStatus())
      },
      (e) => onSaid(String(e)),
    )
  return (
    <SettingsGroup title="Online logs">
      <p className="mb-2 text-xs text-muted">
        All are off until you turn them on. While one is on, each contact you log or correct waits in its queue. Nothing is sent until you press Send now or turn on automatic sending. For POTA, save the file for each park and upload it on the POTA site.
      </p>
      <ul className="flex flex-col gap-2">
        {targets.map((t) => (
          <li key={t.target} className="text-sm">
            <div className="flex items-center justify-between gap-2">
              <label className="flex items-center gap-2">
                <input type="checkbox" role="switch" aria-checked={t.on} checked={t.on} onChange={(e) => run(backend.setSyncTarget(t.target, e.target.checked))} />
                {t.name}
                <span className="text-xs text-muted">{t.takes}</span>
              </label>
              <span className="flex shrink-0 gap-1">
                {t.on && (
                  <Button size="sm" variant="ghost" onClick={() => queue(t.target)}>
                    Queue earlier contacts
                  </Button>
                )}
                {t.failed > 0 && (
                  <Button size="sm" variant="ghost" onClick={() => run(backend.retryFailed(t.target))}>
                    Retry failed
                  </Button>
                )}
              </span>
            </div>
            <p className="font-mono text-xs text-muted" aria-label={`${t.name} queue`}>
              {queueLine(t)}
              {t.lastError ? ` · last error: ${t.lastError}` : ""}
            </p>
            {t.target === "lotw" && t.on && <LotwFields backend={backend} waiting={t.waiting} onSaid={onSaid} onSent={status} />}
            {t.on && isService(t.target) && <ServiceFields backend={backend} target={t.target} name={t.name} waiting={t.waiting} onSaid={onSaid} onSent={status} />}
            {t.on && sendable(t.target) && (
              <label className="mt-1 flex items-center gap-2 text-xs">
                <input type="checkbox" aria-label={`Send to ${t.name} automatically`} checked={auto.some((a) => a.target === t.target)} onChange={(e) => backend.setAutoSend(t.target, e.target.checked).then(setAuto, (error) => onSaid(String(error)))} />
                Send automatically, {t.target === "lotw" ? "every 30 minutes" : "every 5 minutes"}
              </label>
            )}
            {auto.filter((a) => a.target === t.target && a.held && t.on).map((a) => (
              <p key={a.target} role="alert" className="text-xs text-amber">Automatic sending stopped. {a.held}. Correct that, then press Send now to start it again.</p>
            ))}
            {t.waiting + t.failed > 0 && <UnsentList backend={backend} target={t} own={own} onSaid={onSaid} onMarked={setTargets} />}
          </li>
        ))}
      </ul>
    </SettingsGroup>
  )
}

/** The contacts a target does not have yet, and taking them there by file. */
function UnsentList({ backend, target, own, onSaid, onMarked }: { backend: Backend; target: TargetView; own: string; onSaid: (text: string) => void; onMarked: (all: TargetView[]) => void }) {
  const [list, setList] = useState<Unsent[] | null>(null)
  const [written, setWritten] = useState<number[]>([])
  const all = target.waiting + target.failed
  const shown = list !== null
  useEffect(() => {
    if (shown) backend.unsent(target.target).then(setList, (e) => onSaid(String(e)))
  }, [backend, target.target, target.waiting, target.failed, shown, onSaid])
  return (
    <div role="group" aria-label={`Waiting for ${target.name}`} className="mt-1 text-xs text-muted">
      <div className="flex flex-wrap gap-1">
        <Button size="sm" type="button" variant="ghost" aria-expanded={list !== null} onClick={() => setList(list ? null : [])}>{list ? "Hide the list" : "Show waiting contacts"}</Button>
        <Button size="sm" type="button" variant="ghost" onClick={() => backend.exportUnsent(target.target).then((out) => {
          if (!out) return
          onSaid(out.said)
          setWritten(out.ids)
        }, (e) => onSaid(String(e)))}>Export as ADIF…</Button>
        {written.length > 0 && (
          <Button size="sm" type="button" variant="outline" onClick={() => backend.markSent(target.target, written).then((next) => {
            setWritten([])
            onMarked(next)
          }, (e) => onSaid(String(e)))}>Mark {written.length} as uploaded</Button>
        )}
      </div>
      {list && (
        <ul aria-label={`Not at ${target.name} yet`} className="max-h-48 overflow-auto font-mono">
          {list.map((u, i) => (
            <li key={i}>{unsentLine(u, own)}{u.error && <span className="text-amber"> · {u.error}</span>}</li>
          ))}
          {all > list.length && <li>and {all - list.length} older</li>}
        </ul>
      )}
    </div>
  )
}

/** Sending to LoTW, which TQSL signs. */
function LotwFields({ backend, waiting, onSaid, onSent }: { backend: Backend; waiting: number; onSaid: (text: string) => void; onSent: () => void }) {
  const [view, setView] = useState<LotwView | null>(null)
  const [edit, setEdit] = useState({ location: "", call: "" })
  const [sending, setSending] = useState(false)
  const [told, setTold] = useState("")
  // Saving leaves the boxes alone: the next one may be half typed.
  const show = (next: LotwView) => {
    setView(next)
    setTold("")
  }
  useEffect(() => {
    backend.lotwSettings().then((next) => {
      setView(next)
      setEdit({ location: next.location, call: next.call })
    }, (e) => onSaid(String(e)))
  }, [backend, onSaid])
  if (!view) return null
  const keep = () => backend.setLotw(edit.location, edit.call).then(show, (e) => setTold(String(e)))
  // Only what is saved is used, so wait until the boxes are.
  const named = view.location !== "" && view.location === edit.location.trim() && view.call !== "" && view.call === edit.call.trim().toUpperCase()
  return (
    <div role="group" aria-label="LoTW by TQSL" className="mt-1 flex flex-col gap-2 rounded border border-line p-2 text-xs text-muted">
      <p className="break-all">
        {view.found ? <>TQSL: <span className="font-mono">{view.found}</span></> : "TQSL was not found. Install it from ARRL, or choose where it is."}{" "}
        <Button size="sm" variant="ghost" onClick={() => backend.chooseTqsl().then(show, (e) => setTold(String(e)))}>Choose…</Button>
      </p>
      <div className="flex gap-2">
        <label className="flex min-w-0 flex-1 flex-col gap-1">Station location in TQSL
          <input className={cn(FIELD, "w-full font-sans")} maxLength={100} value={edit.location} onChange={(e) => setEdit({ ...edit, location: e.target.value })} onBlur={keep} />
        </label>
        <label className="flex w-28 flex-col gap-1">Its call
          <input className={cn(FIELD, "w-full uppercase")} maxLength={20} value={edit.call} onChange={(e) => setEdit({ ...edit, call: e.target.value })} onBlur={keep} />
        </label>
      </div>
      <Button size="sm" variant="outline" className="self-start" disabled={!named || !view.found || !waiting || sending} onClick={() => {
        const say = (text: string) => {
          setTold(text)
          onSaid(text)
        }
        setSending(true)
        backend.sendLotw().then(say, (e) => say(String(e))).finally(() => {
          setSending(false)
          onSent()
        })
      }}>{sending ? "Sending…" : "Send now"}</Button>
      {told && <p role="status" className="text-ink">{told}</p>}
      <OtherCalls name="LoTW" about="Station location in TQSL" secret={false} calls={(view.others ?? []).map((p) => [p.call, p.location])}
        onAdd={(call, location) => backend.setLotwPlace(location, call).then(show)} onDrop={(call) => backend.setLotwPlace("", call).then(show)} />
      <p>Only contacts made as {view.others?.length ? "these calls" : "this call"} are sent. TQSL keeps your certificate, and asks for its password if it has one.</p>
    </div>
  )
}

/** Who the station on the entry line is, from the lookup services. */
function StationFound({ found, looking, onLookUp }: { found: FoundStation | null; looking: boolean; onLookUp: () => void }) {
  const shown = fromService(found) ? found : null
  return (
    <div aria-label="Station" className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted">
      {shown && <span className="text-ink">{stationParts(shown).join(" · ")}</span>}
      {shown && shown.station.offset !== null && <span title="Without summer time">Standard time there {standardTime(shown.station.offset, new Date())}</span>}
      {shown && <span>{whoSaid(shown)}</span>}
      {shown && shown.station.address.length > 0 && (
        <details>
          <summary className="cursor-pointer hover:text-ink">Address</summary>
          <address className="not-italic">{shown.station.address.map((l, i) => <div key={i}>{l}</div>)}</address>
          {shown.station.position && <div className="font-mono">{shown.station.position}{shown.station.about ? ", from the address" : ""}</div>}
        </details>
      )}
      {!shown && found && !looking && <span>No service knows this call.</span>}
      {!looking && found?.problems.map((p) => <span key={p} className="text-amber">{p}</span>)}
      <Button size="sm" variant="ghost" type="button" tabIndex={-1} disabled={looking} onClick={onLookUp}>{looking ? "Looking up…" : found ? "Look up again" : "Look up"}</Button>
    </div>
  )
}

/** What is known about one call, and a button that asks. */
function CallStation({ backend, call, ask = false }: { backend: Backend; call: string; ask?: boolean }) {
  const [found, setFound] = useState<FoundStation | null>(null)
  const [looking, setLooking] = useState(false)
  const [problem, setProblem] = useState("")
  const live = useRef(true)
  const lookUp = useCallback((again: boolean) => {
    setLooking(true)
    setProblem("")
    backend
      .lookUp(call, again)
      .then((f) => live.current && setFound(f), (e) => live.current && setProblem(String(e)))
      .finally(() => live.current && setLooking(false))
  }, [backend, call])
  useEffect(() => {
    live.current = true
    if (ask) lookUp(false)
    else backend.knownStation(call).then((f) => live.current && setFound((now) => now ?? f), () => {})
    return () => {
      live.current = false
    }
  }, [backend, call, ask, lookUp])
  return (
    <>
      <StationFound found={found} looking={looking} onLookUp={() => lookUp(found !== null)} />
      {problem && <p role="alert" className="text-xs text-amber">{problem}</p>}
    </>
  )
}

/** Look any call up, without touching the entry line. */
function LookUpPanel({ backend, start, on }: { backend: Backend; start: string; on: boolean }) {
  const [typed, setTyped] = useState(start)
  const [call, setCall] = useState(looksWhole(start) ? start.trim().toUpperCase() : "")
  const [past, setPast] = useState<CallAids>(NO_AIDS)
  const box = useRef<HTMLInputElement>(null)
  useEffect(() => {
    const focus = setTimeout(() => box.current?.focus(), 0)
    return () => clearTimeout(focus)
  }, [])
  useEffect(() => {
    if (!call) return
    let live = true
    setPast(NO_AIDS)
    backend.callAids(call).then((a) => live && setPast(a), () => {})
    return () => {
      live = false
    }
  }, [backend, call])
  return (
    <form aria-label="Look up a call" className="flex flex-col gap-2" onSubmit={(e) => {
      e.preventDefault()
      setCall(typed.trim().toUpperCase())
    }}>
      <div className="flex flex-wrap items-end gap-2">
        <label className="flex flex-col gap-1 text-xs text-muted">Call
          <input ref={box} name="lookup-call" autoComplete="off" spellCheck={false} maxLength={20} className={cn(FIELD, "w-40 uppercase")} value={typed} onChange={(e) => setTyped(e.target.value)} />
        </label>
        <Button size="sm" type="submit" disabled={!looksWhole(typed)}>Look up</Button>
      </div>
      {call && (
        <div className="flex flex-col gap-1 text-xs text-muted">
          <p className="font-mono text-sm text-ink">{call}</p>
          {past.country && <p>{countryLine(past.country)}</p>}
          {past.history && historyLine(past.history) && <p>Last time: {historyLine(past.history)}</p>}
          {on && <CallStation key={call} backend={backend} call={call} ask />}
        </div>
      )}
      {!on && <p className="text-xs text-muted">This shows only what your log has. Switch a service on in Settings, Callsign lookup, for more.</p>}
    </form>
  )
}

/** Look up the stations of contacts already in the log and fill the blanks. */
function FillContacts({ backend, rows, onChanged }: { backend: Backend; rows: Row[]; onChanged: (said: string) => void }) {
  const [place, setPlace] = useState(false)
  const [grid, setGrid] = useState(false)
  const [at, setAt] = useState<{ done: number; of: number } | null>(null)
  const [said, setSaid] = useState("")
  const stop = useRef(false)
  useEffect(() => () => {
    stop.current = true
  }, [])
  const run = async () => {
    stop.current = false
    setSaid("")
    const ids = rows.map((r) => r.id)
    const calls = callsToAsk(rows)
    const problems = new Set<string>()
    try {
      for (const [i, call] of calls.entries()) {
        if (stop.current) break
        setAt({ done: i, of: calls.length })
        for (const p of (await backend.lookUp(call, false)).problems) problems.add(p)
      }
      if (stop.current) return setSaid("Stopped. Nothing was filled. The answers so far are kept")
      const text = correctedNote(await backend.fillContacts(ids, place, place && grid))
      setSaid([text, ...problems].join(". "))
      onChanged(text)
    } catch (e) {
      setSaid(String(e))
    } finally {
      setAt(null)
    }
  }
  return (
    <section aria-label="Fill in from lookups" className="flex flex-col gap-2">
      <h3 className="text-sm font-medium">Fill in from lookups</h3>
      <p className="text-xs text-muted">Looks up each station above and fills in its name where that is blank. Contest contacts stay as they are. A place is where the station lives today, so for an old contact it can be wrong, and a filled state or grid counts toward awards.</p>
      <label className="flex items-center gap-2 text-sm"><input type="checkbox" checked={place} disabled={at !== null} onChange={(e) => setPlace(e.target.checked)} />Town, state and county too</label>
      <label className="flex items-center gap-2 text-sm"><input type="checkbox" checked={place && grid} disabled={!place || at !== null} onChange={(e) => setGrid(e.target.checked)} />And the grid</label>
      <div className="flex items-center gap-2">
        {at
          ? <Button size="sm" type="button" variant="outline" onClick={() => { stop.current = true }}>Stop</Button>
          : <Button size="sm" type="button" variant="outline" disabled={!rows.length} onClick={run}>Look up and fill {rows.length}</Button>}
        <span role="status" className="text-xs text-muted">{at ? `Looking up ${at.done + 1} of ${at.of}` : said}</span>
      </div>
    </section>
  )
}

/** Which lookup services are asked, in what order, and what they fill in. */
function LookupSection({ backend, settings, onSettings, onSaid }: { backend: Backend; settings: LookupSettings; onSettings: (s: LookupSettings) => void; onSaid: (text: string) => void }) {
  const run = (work: Promise<LookupSettings>) => work.then(onSettings, (e) => onSaid(String(e)))
  const change = (part: Partial<LookupSettings>) => run(backend.setLookup({ ...settings, ...part }))
  const box = (label: string, key: "auto" | "fill" | "fillGrid", disabled = false) => (
    <label className="flex items-center gap-2 text-sm">
      <input type="checkbox" checked={settings[key]} disabled={disabled} onChange={(e) => change({ [key]: e.target.checked })} />
      {label}
    </label>
  )
  return (
    <SettingsGroup title="Callsign lookup">
      <p className="mb-2 text-xs text-muted">
        Finds the name and location behind a callsign. All are off until you turn them on. They are asked in this order until nothing is missing, and your own log comes last. Answers are kept on this computer for offline use.
      </p>
      <ol className="flex flex-col gap-2">
        {settings.order.map((source, i) => (
          <li key={source} className="text-sm">
            <div className="flex items-center justify-between gap-2">
              <label className="flex items-center gap-2">
                <input type="checkbox" role="switch" aria-checked={settings.on.includes(source)} checked={settings.on.includes(source)} onChange={(e) => change({ on: e.target.checked ? [...settings.on, source] : settings.on.filter((s) => s !== source) })} />
                {i + 1}. {SOURCES[source].name}
              </label>
              {i > 0 && <Button size="sm" variant="ghost" aria-label={`Ask ${SOURCES[source].name} earlier`} onClick={() => change({ order: earlier(settings.order, source) })}>Move up</Button>}
            </div>
            <p className="text-xs text-muted">{SOURCES[source].about}</p>
            {settings.on.includes(source) && <LookupAccount backend={backend} source={source} settings={settings} onSettings={onSettings} />}
          </li>
        ))}
      </ol>
      <div className="mt-3 flex flex-col gap-1">
        {box("Look up a call automatically when I leave the Call field", "auto")}
        {box("Fill the name, town, state and county of new contacts", "fill")}
        {box("Fill the grid too", "fillGrid", !settings.fill)}
      </div>
      <p className="mt-1 text-xs text-muted">Only empty fields are filled, and never in a contest. For a portable call, a park or a summit, only the name is filled. A grid from an address is cut to four characters. Each contact records what was filled and which service gave it.</p>
      {settings.kept > 0 && (
        <p className="mt-1 flex items-center gap-2 text-xs text-muted">
          Answers kept for {settings.kept} {settings.kept === 1 ? "call" : "calls"}
          <Button size="sm" variant="ghost" onClick={() => run(backend.clearLookups())}>Clear</Button>
        </p>
      )}
    </SettingsGroup>
  )
}

function LookupAccount({ backend, source, settings, onSettings }: { backend: Backend; source: Exclude<LookupSource, "lists" | "log">; settings: LookupSettings; onSettings: (s: LookupSettings) => void }) {
  const about = SOURCES[source]
  const [user, setUser] = useState(settings.user)
  const [secret, setSecret] = useState("")
  const [busy, setBusy] = useState(false)
  const [told, setTold] = useState("")
  const saved = !about.secret || settings.saved.includes(source)
  const work = (job: Promise<string>) => {
    setBusy(true)
    setTold("")
    job.then(setTold, (e) => setTold(String(e))).finally(() => setBusy(false))
  }
  return (
    <form aria-label={`${about.name} lookup account`} className="mt-1 flex flex-col gap-2 rounded border border-line p-2 text-xs text-muted" onSubmit={(e) => {
      e.preventDefault()
      work(backend.setLookupAccount(source, user, secret).then((next) => {
        onSettings(next)
        setSecret("")
        return "Saved in this computer's password store"
      }))
    }}>
      {about.secret && (
        <div className="flex gap-2">
          {about.user && (
            <label className="flex min-w-0 flex-1 flex-col gap-1">{about.user}
              <input className={cn(FIELD, "w-full font-sans")} autoComplete="off" spellCheck={false} maxLength={100} value={user} onChange={(e) => setUser(e.target.value)} />
            </label>
          )}
          <label className="flex min-w-0 flex-1 flex-col gap-1">{about.secret}
            <input type="password" className={cn(FIELD, "w-full")} autoComplete="off" maxLength={500} placeholder={saved ? "Saved" : ""} value={secret} onChange={(e) => setSecret(e.target.value)} />
          </label>
        </div>
      )}
      <div className="flex flex-wrap gap-1">
        {about.secret && <Button size="sm" type="submit" variant="outline" disabled={busy || !secret || (Boolean(about.user) && !user.trim())}>Save</Button>}
        <Button size="sm" type="button" variant="outline" disabled={busy || !saved || secret !== ""} onClick={() => work(backend.checkLookup(source))}>{busy ? "Working…" : "Check"}</Button>
        {about.secret && saved && <Button size="sm" type="button" variant="ghost" disabled={busy} onClick={() => work(backend.setLookupAccount(source, "", null).then((next) => {
          onSettings(next)
          return "Removed"
        }))}>Remove</Button>}
      </div>
      {told && <p role="status" className="text-ink">{told}</p>}
    </form>
  )
}

/** The account at a service the Logger reaches itself, and sending to it. */
function ServiceFields({ backend, target, name, waiting, onSaid, onSent }: { backend: Backend; target: ServiceTarget; name: string; waiting: number; onSaid: (text: string) => void; onSent: () => void }) {
  const [account, setAccount] = useState<AccountView | null>(null)
  const [edit, setEdit] = useState({ call: "", nickname: "", secret: "" })
  const [busy, setBusy] = useState("")
  const [told, setTold] = useState("")
  const show = useCallback((all: AccountView[]) => {
    const mine = all.find((a) => a.target === target)
    if (!mine) return
    setAccount(mine)
    setEdit({ call: mine.call, nickname: mine.nickname, secret: "" })
  }, [target])
  useEffect(() => {
    backend.serviceAccounts().then(show, (e) => onSaid(String(e)))
  }, [backend, show, onSaid])
  if (!account) return null
  const about = SERVICES[target]
  const changed = edit.secret !== "" || edit.call.trim().toUpperCase() !== account.call || edit.nickname.trim() !== account.nickname
  const work = (doing: string, job: Promise<string>, after?: () => void) => {
    setBusy(doing)
    setTold("")
    job.then(setTold, (e) => setTold(String(e))).finally(() => {
      setBusy("")
      after?.()
    })
  }
  const box = (key: "call" | "nickname" | "secret", label: string, more: InputHTMLAttributes<HTMLInputElement>) => (
    <label className="flex min-w-0 flex-1 flex-col gap-1">{label}
      <input {...more} autoComplete="off" spellCheck={false} value={edit[key]} onChange={(e) => setEdit({ ...edit, [key]: e.target.value })} className={cn(FIELD, "w-full", more.className)} />
    </label>
  )
  return (
    <form aria-label={`${name} account`} className="mt-1 flex flex-col gap-2 rounded border border-line p-2 text-xs text-muted" onSubmit={(e) => {
      e.preventDefault()
      work("save", backend.setAccount(target, edit.call, edit.nickname, edit.secret).then((all) => {
        show(all)
        return all.find((a) => a.target === target)?.saved ? "Saved" : `Saved. The ${about.secret} for this call is still missing`
      }))
    }}>
      <div className="flex gap-2">
        {box("call", "My callsign", { maxLength: 20, className: "uppercase" })}
        {box("secret", about.secret, { type: "password", maxLength: 500, placeholder: account.saved ? "Saved" : "" })}
      </div>
      {target === "eqsl" && box("nickname", "QTH nickname, only if one call has several accounts", { maxLength: 100, className: "font-sans" })}
      <div className="flex flex-wrap gap-1">
        <Button size="sm" type="submit" variant="outline" disabled={!edit.call.trim() || !changed || busy !== ""}>Save</Button>
        {about.checks && <Button size="sm" type="button" variant="outline" disabled={!account.saved || changed || busy !== ""} onClick={() => work("check", backend.checkAccount(target))}>{busy === "check" ? "Checking…" : "Check"}</Button>}
        <Button size="sm" type="button" variant="outline" disabled={!account.saved || changed || !waiting || busy !== ""} onClick={() => work("send", backend.sendService(target), onSent)}>{busy === "send" ? "Sending…" : "Send now"}</Button>
        {account.saved && <Button size="sm" type="button" variant="ghost" disabled={busy !== ""} onClick={() => work("forget", backend.forgetAccount(target).then((all) => {
          show(all)
          return "Removed"
        }))}>Remove</Button>}
      </div>
      {told && <p role="status" className="text-ink">{told}</p>}
      <OtherCalls name={name} about={about.secret} secret calls={(account.others ?? []).map((o) => [o.call, ""])}
        onAdd={(call, secret) => backend.setOtherAccount(target, call, secret).then(show)} onDrop={(call) => backend.setOtherAccount(target, call, null).then(show)} />
      <p>{about.where} Kept in this computer's password store.</p>
    </form>
  )
}

/** Accounts for contacts made as other calls, such as a club's or a portable one. Not a form: it can sit in one. */
function OtherCalls({ name, about, secret, calls, onAdd, onDrop }: { name: string; about: string; secret: boolean; calls: [call: string, note: string][]; onAdd: (call: string, value: string) => Promise<void>; onDrop: (call: string) => Promise<void> }) {
  const [typed, setTyped] = useState({ call: "", value: "" })
  const [problem, setProblem] = useState("")
  const [busy, setBusy] = useState(false)
  const work = (job: Promise<void>, after?: () => void) => {
    setBusy(true)
    setProblem("")
    job.then(after, (e) => setProblem(String(e))).finally(() => setBusy(false))
  }
  const box = (key: "call" | "value", label: string, more: InputHTMLAttributes<HTMLInputElement>) => (
    <label className="flex min-w-0 flex-1 flex-col gap-1">{label}
      <input {...more} autoComplete="off" spellCheck={false} value={typed[key]} onChange={(e) => setTyped({ ...typed, [key]: e.target.value })} onKeyDown={(e) => e.key === "Enter" && e.preventDefault()} className={cn(FIELD, "w-full", more.className)} />
    </label>
  )
  return (
    <details open={calls.length > 0 || undefined}>
      <summary className="cursor-pointer hover:text-ink">Contacts made as another call{calls.length ? ` (${calls.length})` : ""}</summary>
      <ul aria-label={`Other calls at ${name}`}>
        {calls.map(([call, note]) => (
          <li key={call} className="flex items-center gap-2"><span className="font-mono text-ink">{call}</span> {note}
            <Button size="sm" type="button" variant="ghost" className="ml-auto" disabled={busy} aria-label={`Remove ${call}`} onClick={() => work(onDrop(call))}>Remove</Button>
          </li>
        ))}
      </ul>
      <div className="mt-1 flex flex-wrap items-end gap-2">
        {box("call", "Other call", { maxLength: 20, className: "uppercase" })}
        {box("value", about, secret ? { type: "password", maxLength: 500 } : { maxLength: 100, className: "font-sans" })}
        <Button size="sm" type="button" variant="outline" disabled={busy || !typed.call.trim() || !typed.value.trim()} onClick={() => work(onAdd(typed.call, typed.value), () => setTyped({ call: "", value: "" }))}>Add</Button>
      </div>
      {problem && <p role="alert" className="text-amber">{problem}</p>}
    </details>
  )
}

/** The grids the profile had before, once there is more than one. */
function GridRecord({ grid }: { grid: string }) {
  const [open, setOpen] = useState(false)
  const [list, setList] = useState<ReturnType<typeof readGrids>>([])
  useEffect(() => {
    if (!open) return
    // After a save the window notes the new grid first.
    const soon = setTimeout(() => setList(readGrids()))
    return () => clearTimeout(soon)
  }, [open, grid])
  return (
    <details className="text-xs text-muted" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary className="cursor-pointer">Earlier grid squares</summary>
      {list.length ? (
        <ol className="max-h-32 overflow-auto pt-1 select-text">{list.map((c) => <li key={c.at}>{gridTime(c.at)}: {c.grid ? <span className="font-mono">{c.grid}</span> : "no grid"}{c.from === "gps" ? ", from GPS" : ""}</li>)}</ol>
      ) : <p className="pt-1">No grid was set yet.</p>}
    </details>
  )
}

function ProfileForm({
  backend,
  profile,
  gps,
  onSaved,
}: {
  backend: Backend
  profile: Profile | null
  /** The square the station's GPS receiver is in. */
  gps: string | null
  onSaved: (info: Info) => void
}) {
  const [edit, setEdit] = useState<ProfileEdit>(() => profileFields(profile))
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null)
  useEffect(() => setEdit(profileFields(profile)), [profile])
  const field = (name: Exclude<keyof ProfileEdit, "place">, label: string, hint?: string) => (
    <label className="flex flex-col gap-1 text-xs text-muted">
      {label}
      <input
        name={`profile-${name}`}
        value={edit[name]}
        placeholder={hint}
        onChange={(e) => setEdit({ ...edit, [name]: e.target.value })}
        className={FIELD}
      />
    </label>
  )
  const kind = edit.place.kind
  const refs = edit.place.kind === "home" ? "" : edit.place.refs
  return (
    <form
      aria-label="Station profile"
      className="mb-6 flex flex-col gap-2"
      onSubmit={async (e) => {
        e.preventDefault()
        try {
          onSaved(await backend.saveProfile(edit))
          setSaid({ ok: true, text: "Saved. New contacts use this profile." })
        } catch (error) {
          setSaid({ ok: false, text: error instanceof Error ? error.message : String(error) })
        }
      }}
    >
      <div className="grid grid-cols-2 gap-2">
        {field("call", "My callsign")}
        {field("operator", "Operator", "Same as my callsign")}
        {field("grid", "My grid square")}
        {field("power", "Power in watts")}
        {field("antenna", "Antenna")}
        {field("rig", "Radio")}
      </div>
      {gps && gps !== edit.grid && (
        <p className="text-xs text-muted">GPS reports {gps}.{" "}
          <Button size="sm" type="button" variant="ghost" onClick={() => setEdit({ ...edit, grid: gps })}>Fill in</Button>
        </p>
      )}
      <StationOffer ask={backend.stationIdentity} own={{ call: edit.call ?? "", grid: edit.grid ?? "" }} onUse={({ call, grid }) => setEdit({ ...edit, ...(call && { call }), ...(grid && { grid }) })} />
      <GridRecord grid={profile?.grid ?? ""} />
      <fieldset className="flex flex-wrap items-center gap-3 text-sm">
        <legend className="mb-1 text-xs text-muted">Operating from</legend>
        {(
          [
            ["home", "Home"],
            ["parks", "Parks (POTA)"],
            ["summit", "Summit (SOTA)"],
          ] as const
        ).map(([k, label]) => (
          <label key={k} className="flex items-center gap-1">
            <input
              type="radio"
              name="profile-place"
              checked={kind === k}
              onChange={() => setEdit({ ...edit, place: k === "home" ? { kind: k } : { kind: k, refs } })}
            />
            {label}
          </label>
        ))}
        {kind !== "home" ? (
          <input
            aria-label={kind === "parks" ? "Park references, comma separated" : "Summit reference"}
            value={refs}
            placeholder={kind === "parks" ? "US-9998,US-9997" : "W1/HA-001"}
            onChange={(e) => setEdit({ ...edit, place: { kind, refs: e.target.value } })}
            className={FIELD}
          />
        ) : null}
      </fieldset>
      <div className="flex items-center gap-2">
        <Button size="sm" type="submit">
          Save profile
        </Button>
        {said ? (
          <span role={said.ok ? "status" : "alert"} className={cn("text-xs", said.ok ? "text-muted" : "text-amber")}>
            {said.text}
          </span>
        ) : null}
      </div>
    </form>
  )
}

/**
 * Paper cards: queue the contacts the log shows, print one card or label
 * per station, mark them sent once the print is confirmed, and record cards
 * that arrive. Each change is a revision in the contact's history.
 */
/** Fetching confirmations with the operator's account at LoTW or eQSL. */
function FetchConfirmations({ backend, source, busy, onFetch }: { backend: Backend; source: "lotw" | "eqsl"; busy: boolean; onFetch: (all: boolean) => Promise<void> }) {
  const [account, setAccount] = useState<AccountView | null>(null)
  const [edit, setEdit] = useState<{ call: string; secret: string } | null>(null)
  const [problem, setProblem] = useState("")
  const show = useCallback((all: AccountView[]) => setAccount(all.find((a) => a.target === source) ?? null), [source])
  const load = useCallback(() => backend.serviceAccounts().then(show, (e) => setProblem(String(e))), [backend, show])
  useEffect(() => {
    load()
  }, [load])
  if (!account) return null
  const name = source === "lotw" ? "LoTW" : "eQSL"
  const who = source === "lotw" ? "LoTW user name" : "eQSL call"
  const typed = edit ?? { call: account.call, secret: "" }
  return (
    <div className="flex flex-col gap-1 text-xs text-muted">
      {(!account.saved || edit) && (
        <form aria-label={`${name} website account`} className="flex flex-wrap items-end gap-2" onSubmit={(e) => {
          e.preventDefault()
          setProblem("")
          backend.setAccount(source, typed.call, account.nickname, typed.secret).then((all) => {
            show(all)
            setEdit(null)
          }, (e) => setProblem(String(e)))
        }}>
          <label className="flex min-w-0 flex-col gap-1">{who}<input className={cn(FIELD, "w-full")} maxLength={100} autoComplete="off" value={typed.call} onChange={(e) => setEdit({ ...typed, call: e.target.value })} /></label>
          <label className="flex min-w-0 flex-col gap-1">Password<input type="password" className={cn(FIELD, "w-full")} maxLength={500} autoComplete="off" value={typed.secret} onChange={(e) => setEdit({ ...typed, secret: e.target.value })} /></label>
          <Button size="sm" type="submit" variant="outline" disabled={!typed.call.trim() || !typed.secret}>Save</Button>
        </form>
      )}
      {account.saved && !edit && (
        <div className="flex flex-wrap items-center gap-1">
          <Button size="sm" variant="outline" disabled={busy} onClick={() => onFetch(false).then(load)}>{busy ? "Working…" : account.fetchedMs ? "Download new" : "Download all"}</Button>
          {account.fetchedMs > 0 && <Button size="sm" variant="ghost" disabled={busy} onClick={() => onFetch(true).then(load)}>Download all again</Button>}
          <Button size="sm" variant="ghost" disabled={busy} onClick={() => setEdit({ call: account.call, secret: "" })}>Account…</Button>
          <Button size="sm" variant="ghost" disabled={busy} onClick={() => backend.forgetAccount(source).then(show, (e) => setProblem(String(e)))}>Remove</Button>
        </div>
      )}
      {problem && <p role="alert" className="text-amber">{problem}</p>}
      <p>
        {account.saved
          ? `${account.fetchedMs ? `Last downloaded ${new Date(account.fetchedMs).toISOString().slice(0, 16).replace("T", " ")} UTC` : "Never downloaded"} as ${account.call}.${account.problem ? ` The last try failed: ${account.problem}.` : ""}`
          : `The password is kept in this computer's password store. ${name} takes it in the address of a secure connection.`}
      </p>
    </div>
  )
}

/** Read a downloaded report of confirmations into the log. */
function ReadConfirmations({ backend, onChanged, onContact }: { backend: Backend; onChanged: (said: string) => void; onContact: (id: number) => void }) {
  const [source, setSource] = useState<"lotw" | "eqsl">("lotw")
  const [view, setView] = useState<ConfirmedView | null>(null)
  const [problem, setProblem] = useState("")
  const [reading, setReading] = useState(false)
  const read = async (work: Promise<ConfirmedView | null>) => {
    setReading(true)
    setProblem("")
    try {
      const next = await work
      if (!next) return
      setView(next)
      onChanged(confirmedNote(next))
    } catch (e) {
      setProblem(String(e))
    } finally {
      setReading(false)
    }
  }
  const more = (shown: number, all: number) => shown < all && <li className="text-muted">and {all - shown} more</li>
  return (
    <section aria-label="Read confirmations" className="flex flex-col gap-1">
      <div className="flex flex-wrap items-end gap-2">
        <label className="flex flex-col gap-1 text-xs text-muted">
          Confirmations from
          <select aria-label="Report from" value={source} onChange={(e) => setSource(e.target.value as "lotw" | "eqsl")} className={cn(FIELD, "font-sans")}>
            <option value="lotw">LoTW</option>
            <option value="eqsl">eQSL</option>
          </select>
        </label>
        <Button size="sm" variant="outline" disabled={reading} onClick={() => read(backend.readConfirmations(source))}>Open file…</Button>
      </div>
      <FetchConfirmations key={source} backend={backend} source={source} busy={reading} onFetch={(all) => read(backend.fetchConfirmations(source, all))} />
      {problem && <p role="alert" className="text-xs text-amber">{problem}</p>}
      {view && (
        <div className="text-xs">
          <p role="status">{confirmedNote(view)}</p>
          {view.elsewhere > 0 && (
            <details><summary className="cursor-pointer">{view.elsewhere} give another place than your log</summary>
              <ul className="max-h-32 overflow-auto">
                {view.differs.map(({ row, said }) => <li key={row.id}><button type="button" className="font-mono underline" onClick={() => onContact(row.id)}>{row.call}</button> <span className="font-mono">{row.date} {row.band}</span> {said}</li>)}
                {more(view.differs.length, view.elsewhere)}
              </ul>
              <p className="text-muted">Your log keeps its own. Awards has a choice of whose place counts.</p>
            </details>
          )}
          {view.missing > 0 && <details><summary className="cursor-pointer">{view.missing} not in your log</summary><ul className="max-h-32 overflow-auto font-mono">{view.notLogged.map((l, i) => <li key={i}>{l}</li>)}{more(view.notLogged.length, view.missing)}</ul></details>}
          {view.unread > 0 && <details><summary className="cursor-pointer">{view.unread} could not be read</summary><ul className="max-h-32 overflow-auto">{view.problems.map((l, i) => <li key={i}>{l}</li>)}{more(view.problems.length, view.unread)}</ul></details>}
        </div>
      )}
    </section>
  )
}

function QslPanel({
  backend,
  rows,
  station,
  onChanged,
  onContact,
}: {
  onContact: (id: number) => void
  backend: Backend
  rows: Row[]
  station: string | null
  onChanged: (said: string) => void
}) {
  const [queueRoute, setQueueRoute] = useState<QslRoute>("bureau")
  const [filter, setFilter] = useState<QslRoute | "">("")
  const [perCard, setPerCard] = useState("6")
  const [layout, setLayout] = useState<QslLayout>(() => (localStorage.getItem(QSL_LAYOUT_KEY) === "cards" ? "cards" : "labels"))
  const [cards, setCards] = useState<CardView[]>([])
  const [printed, setPrinted] = useState(false)
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null)
  const [got, setGot] = useState({ call: "", from: "", to: "", route: "bureau" as QslRoute })
  const [found, setFound] = useState<Row[] | null>(null)
  const fail = (e: unknown) => setSaid({ ok: false, text: e instanceof Error ? e.message : String(e) })

  const load = useCallback(async () => {
    const n = perCardFrom(perCard)
    if (typeof n === "string") return setSaid({ ok: false, text: n })
    try {
      setCards(await backend.qslQueue(filter || null, n))
    } catch (e) {
      fail(e)
    }
  }, [backend, filter, perCard])
  useEffect(() => {
    load()
  }, [load])

  const mark = async (ids: number[], action: Parameters<Backend["markQsl"]>[1], text: (n: number) => string) => {
    try {
      const n = await backend.markQsl(ids, action)
      setSaid({ ok: true, text: text(n) })
      if (n) onChanged(text(n))
      await load()
    } catch (e) {
      fail(e)
    }
  }
  const label = "flex flex-col gap-1 text-xs text-muted"
  const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`

  return (
    <div className="flex flex-col gap-4 text-sm">
      <ReadConfirmations backend={backend} onChanged={onChanged} onContact={onContact} />
      <section aria-label="Queue cards" className="flex flex-wrap items-end gap-2">
        <label className={label}>
          Queue the {rows.length} contacts the log shows, by
          <select aria-label="Queue route" value={queueRoute} onChange={(e) => setQueueRoute(e.target.value as QslRoute)} className={cn(FIELD, "font-sans")}>
            {ROUTES.map(([r, name]) => (
              <option key={r} value={r}>
                {name}
              </option>
            ))}
          </select>
        </label>
        <Button
          size="sm"
          variant="outline"
          disabled={!rows.length}
          onClick={() =>
            mark(
              rows.map((r) => r.id),
              { kind: "queue", route: queueRoute },
              (n) => `Queued ${plural(n, "contact")} for ${routeName(queueRoute).toLowerCase()} cards`,
            )
          }
        >
          Queue
        </Button>
      </section>

      <section aria-label="Cards to send" className="flex flex-col gap-2 border-t border-line pt-3">
        <h3 className="font-medium">To send · {queueNote(cards)}</h3>
        <div className="flex flex-wrap items-end gap-2">
          <label className={label}>
            Route
            <select aria-label="Route" value={filter} onChange={(e) => setFilter(e.target.value as QslRoute | "")} className={cn(FIELD, "font-sans")}>
              <option value="">All</option>
              {ROUTES.map(([r, name]) => (
                <option key={r} value={r}>
                  {name}
                </option>
              ))}
            </select>
          </label>
          <label className={label}>
            Contacts per card
            <input aria-label="Contacts per card" value={perCard} onChange={(e) => setPerCard(e.target.value)} className={cn(FIELD, "w-16")} />
          </label>
          <label className={label}>
            Layout
            <select
              aria-label="Layout"
              value={layout}
              onChange={(e) => {
                const v = e.target.value as QslLayout
                localStorage.setItem(QSL_LAYOUT_KEY, v)
                setLayout(v)
              }}
              className={cn(FIELD, "font-sans")}
            >
              <option value="labels">Labels, 3 across</option>
              <option value="cards">One card per page</option>
            </select>
          </label>
          <Button
            size="sm"
            disabled={!cards.length}
            onClick={() => {
              window.print()
              setPrinted(true)
            }}
          >
            Print…
          </Button>
        </div>
        {printed && cards.length > 0 && (
          <div role="group" aria-label="Confirm the print" className="flex items-center gap-2 rounded-md border border-line p-2">
            <span>Did the {plural(cards.length, "card")} print?</span>
            <Button
              size="sm"
              onClick={() => {
                setPrinted(false)
                mark(cardIds(cards), { kind: "sent" }, (n) => `Marked ${plural(n, "contact")} sent`)
              }}
            >
              Mark {plural(cardIds(cards).length, "contact")} sent
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setPrinted(false)}>
              Not yet
            </Button>
          </div>
        )}
        <ul aria-label="Cards" className="flex flex-col gap-1">
          {cards.map((c) => (
            <li key={`${c.call}-${c.rows[0].id}`} className="flex items-center justify-between gap-2">
              <span className="font-mono">
                {cardTo(c)} · {routeName(c.route)} · {c.rows.map((r) => `${r.date} ${r.band} ${r.mode}`).join(", ")}
              </span>
              <Button
                size="sm"
                variant="ghost"
                onClick={() =>
                  mark(
                    c.rows.map((r) => r.id),
                    { kind: "unqueue" },
                    (n) => `Took ${plural(n, "contact")} out of the queue`,
                  )
                }
              >
                Remove
              </Button>
            </li>
          ))}
        </ul>
      </section>

      <section aria-label="Cards received" className="flex flex-col gap-2 border-t border-line pt-3">
        <h3 className="font-medium">Received</h3>
        <form
          className="flex flex-wrap items-end gap-2"
          onSubmit={async (e) => {
            e.preventDefault()
            try {
              setFound(await backend.contactsWith(got.call, got.from || null, got.to || null))
            } catch (error) {
              fail(error)
            }
          }}
        >
          <label className={label}>
            Call
            <input aria-label="Received call" value={got.call} onChange={(e) => setGot({ ...got, call: e.target.value })} className={cn(FIELD, "w-28 uppercase")} />
          </label>
          <label className={label}>
            From
            <input aria-label="From day" placeholder="YYYY-MM-DD" value={got.from} onChange={(e) => setGot({ ...got, from: e.target.value })} className={cn(FIELD, "w-28")} />
          </label>
          <label className={label}>
            To
            <input aria-label="To day" placeholder="YYYY-MM-DD" value={got.to} onChange={(e) => setGot({ ...got, to: e.target.value })} className={cn(FIELD, "w-28")} />
          </label>
          <label className={label}>
            By
            <select aria-label="Received route" value={got.route} onChange={(e) => setGot({ ...got, route: e.target.value as QslRoute })} className={cn(FIELD, "font-sans")}>
              {ROUTES.map(([r, name]) => (
                <option key={r} value={r}>
                  {name}
                </option>
              ))}
            </select>
          </label>
          <Button size="sm" variant="outline" type="submit">
            Find
          </Button>
        </form>
        {found && (
          <div className="flex items-center gap-2">
            <span className="font-mono text-xs">{found.length ? found.map((r) => `${r.date} ${r.time} ${r.band} ${r.mode}`).join(", ") : "No contacts"}</span>
            {found.length > 0 && (
              <Button
                size="sm"
                onClick={() => {
                  mark(
                    found.map((r) => r.id),
                    { kind: "received", route: got.route },
                    (n) => `Recorded a card for ${plural(n, "contact")}`,
                  )
                  setFound(null)
                }}
              >
                Mark {plural(found.length, "contact")} received
              </Button>
            )}
          </div>
        )}
      </section>

      {said && (
        <p role={said.ok ? "status" : "alert"} className={cn("text-xs", said.ok ? "text-muted" : "text-amber")}>
          {said.text}
        </p>
      )}

      {createPortal(<QslPrint cards={cards} layout={layout} station={station} />, document.getElementById("print-area") ?? document.body)}
    </div>
  )
}

/** What Print puts on paper. Hidden on screen. */
function QslPrint({ cards, layout, station }: { cards: CardView[]; layout: QslLayout; station: string | null }) {
  return (
    <div className={cn("bg-white text-black", layout === "labels" && "grid grid-cols-3 gap-2")}>
      {cards.map((c) => (
        <article
          key={`${c.call}-${c.rows[0].id}`}
          className={cn("border border-black p-2 text-xs", layout === "cards" && "break-after-page")}
        >
          <p className="text-base font-bold">To: {cardTo(c)}</p>
          {station && <p>From: {station}</p>}
          <table className="mt-1 w-full font-mono">
            <thead>
              <tr>
                {["Date", "UTC", "Band", "Mode", "RST"].map((h) => (
                  <th key={h} className="text-left">
                    {h}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {c.rows.map((r) => (
                <tr key={r.id}>
                  <td>{r.date}</td>
                  <td>{r.time}</td>
                  <td>{r.band}</td>
                  <td>{r.mode}</td>
                  <td>{r.rstSent}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <p className="mt-1">Via {routeName(c.route).toLowerCase()} · TNX QSO</p>
        </article>
      ))}
    </div>
  )
}

/**
 * One correction for the contacts the log shows (narrow them with a search
 * first), and a finder for contacts logged twice.
 */
const ACTIVATION_KEY = "fathomlogger.field.key"

/** Contacts that two field computers changed differently, for the operator to settle. */
type LiveStand = { view: LiveView | null; problem: string | null }
type Exchange = { view: ShareView | null; problem: string | null; at: string; busy: boolean }

/** Compare the coordinator's fingerprint, then send the code. */
function JoinForm({ backend, share, onJoined }: { backend: Backend; share: Share; onJoined: () => void }) {
  const direct = share.way === "direct"
  const [address, setAddress] = useState("")
  const [print, setPrint] = useState<string | null>(null)
  const [code, setCode] = useState("")
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)
  const act = async (what: () => Promise<void>) => {
    if (busy) return
    setBusy(true)
    setProblem(null)
    try {
      await what()
    } catch (e) {
      setProblem(String(e))
    } finally {
      setBusy(false)
    }
  }
  const named = /^[A-Za-z0-9 -]{1,24}$/.test(share.label.trim())
  return (
    <div className="flex flex-col gap-2">
      <form className="flex flex-wrap items-end gap-2" onSubmit={(e) => {
        e.preventDefault()
        void act(async () => {
          setPrint(null)
          setPrint(await backend.liveLook(address.trim()))
        })
      }}>
        <label className="flex flex-col gap-1 text-xs text-muted">
          {direct ? "Address of the other computer" : "Coordinator's address"}
          <input className={cn(FIELD, "w-44 font-mono")} value={address} placeholder="192.168.1.20:7330" onChange={(e) => {
            setAddress(e.target.value)
            setPrint(null)
          }} />
        </label>
        <Button size="sm" variant="outline" type="submit" disabled={busy || !address.trim()}>Find</Button>
      </form>
      {print && (
        <form className="flex flex-col gap-2" onSubmit={(e) => {
          e.preventDefault()
          void act(async () => {
            await backend.liveJoin({ address: address.trim(), fingerprint: print, code, label: share.label.trim(), direct })
            onJoined()
          })
        }}>
          <p>Compare this with the fingerprint on the {direct ? "other" : "coordinator's"} screen. If any group differs, stop: another computer is answering.</p>
          <p className="break-words rounded-md border border-line p-2 font-mono text-xs" aria-label="Fingerprint">{print}</p>
          <div className="flex flex-wrap items-end gap-2">
            <label className="flex flex-col gap-1 text-xs text-muted">
              {direct ? "Code from that computer" : "Code from the coordinator"}
              <input className={cn(FIELD, "w-36 font-mono uppercase")} value={code} autoComplete="off" maxLength={12} onChange={(e) => setCode(e.target.value)} />
            </label>
            <Button size="sm" type="submit" disabled={busy || !code.trim() || !named || (direct && !share.address.trim())}>They match, join</Button>
          </div>
          {!named && <p className="text-xs text-muted">Name this computer first, with up to 24 letters, digits, spaces or dashes.</p>}
          {direct && !share.address.trim() && <p className="text-xs text-muted">Type the address this computer listens at first.</p>}
        </form>
      )}
      {problem && <p role="alert" className="text-xs text-amber">{problem}</p>}
    </div>
  )
}

/** Live sharing while it is on: who is here, who asks, and where the contacts are. */
function LivePanel({ backend, live, keyFile, onLook }: { backend: Backend; live: LiveStand; keyFile: string | null; onLook: () => void }) {
  const [problem, setProblem] = useState<string | null>(null)
  const [final, setFinal] = useState<{ ok: boolean; text: string } | null>(null)
  const [sure, setSure] = useState<string | null>(null)
  const box = useRef<HTMLDivElement>(null)
  const { view } = live
  const act = async (what: Promise<void>) => {
    setProblem(null)
    // The button may go. Focus stays in the dialog, for Esc.
    box.current?.focus()
    try {
      await what
    } catch (e) {
      setProblem(String(e))
    }
    onLook()
  }
  const wrong = problem ?? live.problem ?? view?.problem
  const lead = view?.state === "open"
  return (
    <div ref={box} tabIndex={-1} className="flex flex-col gap-2 outline-none">
      {wrong && <p role="alert" className="text-xs text-amber">{wrong}. Contacts are saved here in any case.</p>}
      {view && (
        <>
          <div role="status">
            <p>{liveLine(view)}</p>
            <p>{liveCopies(view)}</p>
          </div>
          {view.computers.length > 0 && (
            <ul aria-label="Computers in this log" className="flex flex-col gap-1 text-xs text-muted">
              {view.computers.map((c) => (
                <li key={c.id} className="flex items-center justify-between gap-2">
                  {liveComputer(c)}
                  {lead && (
                    <Button size="sm" variant="ghost" onBlur={() => setSure(null)} onClick={() => {
                      if (sure !== c.id) return setSure(c.id)
                      setSure(null)
                      void act(backend.liveRemove(c.id))
                    }}>
                      {sure === c.id ? `Really remove ${c.name}?` : "Remove"}
                    </Button>
                  )}
                </li>
              ))}
            </ul>
          )}
          {view.asking.map((a) => (
            <div key={a.id} role="group" aria-label={`${a.name} asks to join`} className="flex items-center justify-between gap-2 rounded-md border border-line p-2">
              <span><strong>{a.name}</strong> at {a.from} asks to join</span>
              <span className="flex shrink-0 gap-2">
                <Button size="sm" variant="ghost" onClick={() => void act(backend.liveDecide(a.id, false))}>Refuse</Button>
                <Button size="sm" onClick={() => void act(backend.liveDecide(a.id, true))}>Accept</Button>
              </span>
            </div>
          ))}
          {lead && !view.invitation && (
            <Button size="sm" variant="outline" className="self-start" onClick={() => void act(backend.liveInvite(true))}>Add a computer…</Button>
          )}
          {lead && view.invitation && (
            <div className="flex flex-col gap-1 rounded-md border border-line p-2">
              <p>On the other computer choose <strong>{view.direct ? "Network: every computer with every other" : "Network: join a coordinator"}</strong>, then type:</p>
              <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1">
                <dt className="text-muted">Address</dt>
                <dd className="font-mono">{view.address}</dd>
                <dt className="text-muted">Code</dt>
                <dd className="font-mono text-lg">{spokenCode(view.invitation.code)}</dd>
                <dt className="text-muted">Fingerprint</dt>
                <dd className="break-words font-mono text-xs">{view.fingerprint}</dd>
              </dl>
              <p className="text-xs text-muted">Good once, for {Math.ceil(view.invitation.seconds / 60)} min. Check that the other screen shows the same fingerprint.</p>
              <Button size="sm" variant="ghost" className="self-start" onClick={() => void act(backend.liveInvite(false))}>Close the code</Button>
            </div>
          )}
          {keyFile && view.shared > 0 && (
            <div className="flex flex-col gap-1">
              <Button size="sm" variant="outline" className="self-start" onClick={async () => {
                setFinal(null)
                try {
                  const text = await backend.exportFinal(keyFile)
                  setFinal(text ? { ok: true, text } : null)
                } catch (e) {
                  setFinal({ ok: false, text: String(e) })
                }
              }}>Export the final log…</Button>
              <p className="text-xs text-muted">The shared contacts, once every computer is here and holds the same. A list of them goes beside the file.</p>
              {final && (final.ok ? <p role="status">{final.text}</p> : <p role="alert" className="text-xs text-amber">Not final yet: {final.text}.</p>)}
            </div>
          )}
        </>
      )}
    </div>
  )
}

function SharedPanel({ backend, share, keyFile, exchange, live, onKeyFile, onShare, onExchange, onLook, onChanged }: {
  backend: Backend
  share: Share
  /** Where the key is, never the key itself. */
  keyFile: string | null
  exchange: Exchange
  live: LiveStand
  onKeyFile: (path: string) => void
  onLook: () => void
  onShare: (next: Share) => void
  onExchange: () => void
  onChanged: (said: string) => void
}) {
  const [log, setLog] = useState<SharedLog | null>(null)
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null)
  const [busy, setBusy] = useState(false)
  const panel = useRef<HTMLDivElement>(null)
  // Live sharing is looked at often. Read the conflicts again only when they can differ.
  const stored = live.view && `${live.view.changes} ${live.view.shared} ${live.view.conflicts}`
  const [addresses, setAddresses] = useState<string[]>([])
  useEffect(() => {
    if (share.way === "lead" || share.way === "direct") backend.liveAddresses().then(setAddresses, () => {})
  }, [backend, share.way])
  useEffect(() => {
    setLog(null)
    setSaid(null)
  }, [keyFile])
  // An exchange can bring or settle conflicts. The list stays in place meanwhile.
  useEffect(() => {
    if (!keyFile) return
    let live = true
    backend.sharedContacts(keyFile).then(
      (l) => live && setLog(l),
      (e) => live && setSaid({ ok: false, text: String(e) }),
    )
    return () => {
      live = false
    }
  }, [backend, keyFile, exchange.view, stored])
  const useKey = async (from: Promise<string | null>) => {
    try {
      const path = await from
      if (!path) return
      onKeyFile(path)
      // Another key is another activation, so sharing starts again by hand.
      onShare({ ...share, on: false })
    } catch (e) {
      setSaid({ ok: false, text: String(e) })
    }
  }
  const missing = shareProblem(share, keyFile)
  const keep = async (contact: string, side: ConflictSide) => {
    if (!keyFile || busy) return
    setBusy(true)
    try {
      setLog(await backend.resolveConflict(keyFile, contact, side.version))
      // The button goes with its conflict. Focus stays in the dialog, for Esc.
      panel.current?.focus()
      const text = settledNote(side)
      setSaid({ ok: true, text })
      onChanged(text)
    } catch (e) {
      setSaid({ ok: false, text: String(e) })
    } finally {
      setBusy(false)
    }
  }
  return (
    <div ref={panel} tabIndex={-1} className="flex flex-col gap-3 outline-none">
      <p className="text-sm text-muted">
        When two field computers change the same contact, both versions are kept until you choose. The other version stays in the contact's shared history.
      </p>
      {(!keyComes(share) || keyFile) && (
        <div className="flex items-center justify-between gap-2 text-sm">
          <span className="min-w-0">
            Activation key
            <span className="block truncate text-xs text-muted" title={keyFile ?? undefined}>
              {keyFile ?? "Not chosen"}
            </span>
          </span>
          <span className="flex shrink-0 gap-2">
            <Button size="sm" variant="ghost" disabled={keyComes(share)} onClick={() => useKey(backend.newActivationKey())}>
              New key…
            </Button>
            <Button size="sm" variant="outline" disabled={keyComes(share)} onClick={() => useKey(backend.pickFile("activationKey"))}>
              Choose…
            </Button>
          </span>
        </div>
      )}
      <section aria-label="How to share" className="flex flex-col gap-2 border-t border-line pt-3 text-sm">
        <fieldset disabled={share.on} className="flex flex-col gap-1">
          <legend className="mb-1 text-xs text-muted">{share.on ? "Turn sharing off to change this" : "How the computers share"}</legend>
          {SHARE_WAYS.map(([way, label]) => (
            <label key={way} className="flex items-center gap-2">
              <input type="radio" name="share-way" checked={share.way === way} onChange={() => onShare({ ...share, way })} />
              {label}
            </label>
          ))}
        </fieldset>
        {share.way === "folder" && (
          <div className="flex items-center justify-between gap-2">
            <span className="min-w-0">
              Shared folder
              <span className="block truncate text-xs text-muted" title={share.folder ?? undefined}>
                {share.folder ?? "Not chosen"}
              </span>
            </span>
            <Button size="sm" variant="outline" aria-label="Choose the shared folder" onClick={async () => {
              const folder = await backend.pickFolder()
              if (folder) onShare({ ...share, folder })
            }}>
              Choose…
            </Button>
          </div>
        )}
        <div className="flex flex-wrap items-end gap-3">
          <label className="flex flex-col gap-1 text-xs text-muted">
            This computer's name
            <input className={cn(FIELD, "w-40")} maxLength={24} disabled={share.on && share.way !== "folder"} value={share.label} placeholder="Tent 1" onChange={(e) => onShare({ ...share, label: e.target.value })} />
          </label>
          <label className="flex flex-col gap-1 text-xs text-muted">
            Share contacts from (UTC)
            <input type="datetime-local" className={FIELD} disabled={share.on && share.way !== "folder"} value={share.since} onChange={(e) => e.target.value && onShare({ ...share, since: e.target.value.slice(0, 16) })} />
          </label>
          {(share.way === "lead" || share.way === "direct") && (
            <label className="flex flex-col gap-1 text-xs text-muted">
              Listen at
              <input className={cn(FIELD, "w-44 font-mono")} list="own-addresses" disabled={share.on} value={share.address} placeholder="192.168.1.20:7330" onChange={(e) => onShare({ ...share, address: e.target.value })} />
              <datalist id="own-addresses">{addresses.map((a) => <option key={a} value={a} />)}</datalist>
            </label>
          )}
        </div>
        {share.way === "join" && !isJoined(share) ? (
          <JoinForm key="join" backend={backend} share={share} onJoined={() => onShare(withJoined(share, true))} />
        ) : (
          <>
            <div className="flex items-center gap-3">
              <label className="flex items-center gap-2 font-medium">
                <input type="checkbox" checked={share.on} disabled={!share.on && missing !== null} onChange={(e) => onShare({ ...share, on: e.target.checked })} />
                Share this log
              </label>
              {share.on && share.way === "folder" && <Button size="sm" variant="ghost" disabled={exchange.busy} onClick={onExchange}>Exchange now</Button>}
              {(isJoined(share) || share.on) && (share.way === "join" || share.way === "direct") && (
                <Button size="sm" variant="ghost" onClick={async () => {
                  panel.current?.focus()
                  // While it still runs, so that the others are told.
                  await backend.liveLeave(share.way === "direct").catch((e) => setSaid({ ok: false, text: String(e) }))
                  onShare(withJoined(share, false))
                }}>
                  Leave this log
                </Button>
              )}
            </div>
            {missing && <p className="text-xs text-muted">{missing}.</p>}
            {share.way === "direct" && !share.on && (
              <div role="group" aria-label="Join with a code" className="flex flex-col gap-2 rounded-md border border-line p-2">
                <p className="text-xs text-muted">
                  {isJoined(share) ? "If all of them moved to other addresses, join again with a code from any one." : "To get into a log that others share already, join any one of them with a code."}
                </p>
                <JoinForm backend={backend} share={share} onJoined={() => onShare(withJoined(share, true))} />
              </div>
            )}
          </>
        )}
        {share.on && share.way !== "folder" && <LivePanel backend={backend} live={live} keyFile={live.view?.keyFile ?? keyFile} onLook={onLook} />}
        {share.on && share.way === "folder" && exchange.problem && (
          <p role="alert" className="text-xs text-amber">
            {exchange.problem}. Contacts are saved here and are exchanged once the folder can be used.
          </p>
        )}
        {share.on && share.way === "folder" && exchange.view && (
          <div role="status">
            <p>{copiesLine(exchange.view)}</p>
            <ul className="text-xs text-muted">
              {exchange.view.computers.map((c) => <li key={c.name}>{computerLine(c)}</li>)}
              {exchange.view.problems.map((p) => <li key={p} className="text-amber">Left out {p}</li>)}
            </ul>
            <p className="text-xs text-muted">Last exchange {exchange.at} UTC</p>
          </div>
        )}
      </section>
      {log ? <p className="text-sm">{sharedLine(log)}</p> : null}
      {said ? (
        <p role={said.ok ? "status" : "alert"} className={cn("text-xs", said.ok ? "text-muted" : "text-amber")}>
          {said.text}
        </p>
      ) : null}
      {log?.conflicts.length ? (
        <ul aria-label="Conflicts" className="flex max-h-[50vh] flex-col gap-3 overflow-auto">
          {log.conflicts.map((c) => {
            const { row, station } = c.sides[0]
            return (
              <li key={c.contact} className="overflow-x-auto rounded-md border border-line p-3">
                <table className="w-full text-left text-sm">
                  <caption className="mb-2 text-left font-mono">
                    {row.call} {row.date} {row.time} {row.band} {row.mode}
                    {station ? <span className="text-muted"> logged by {station}</span> : null}
                  </caption>
                  <thead>
                    <tr>
                      <td />
                      {c.sides.map((side) => (
                        <th key={side.version} scope="col" className="pb-1 pr-3 text-xs font-medium">
                          {sideTitle(side)}
                        </th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {c.differences.map((d) => (
                      <tr key={d.name} className="align-top">
                        <th scope="row" className="pr-3 font-mono text-xs font-normal text-muted">
                          {d.name}
                        </th>
                        {d.values.map((value, i) => (
                          <td key={c.sides[i].version} className="break-words pr-3 font-mono">
                            {value ?? <span className="font-sans text-muted">empty</span>}
                          </td>
                        ))}
                      </tr>
                    ))}
                    <tr>
                      <td />
                      {c.sides.map((side) => (
                        <td key={side.version} className="pr-3 pt-2">
                          <Button
                            size="sm"
                            variant="outline"
                            disabled={busy}
                            aria-label={`Keep ${side.deleted ? "deleted" : "this version"}: ${row.call}, ${sideTitle(side)}`}
                            onClick={() => keep(c.contact, side)}
                          >
                            {side.deleted ? "Keep deleted" : "Save this view"}
                          </Button>
                        </td>
                      ))}
                    </tr>
                  </tbody>
                </table>
              </li>
            )
          })}
        </ul>
      ) : null}
    </div>
  )
}

function CorrectPanel({
  backend,
  rows,
  searching,
  lookup,
  onChanged,
  onDeleted,
}: {
  backend: Backend
  rows: Row[]
  searching: boolean
  lookup: boolean
  onChanged: (said: string) => void
  onDeleted: (row: Row) => void
}) {
  const [kind, setKind] = useState<FixKind>("band")
  const [value, setValue] = useState("")
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null)
  const [minutes, setMinutes] = useState("2")
  const [groups, setGroups] = useState<Row[][] | null>(null)
  const findDupes = async () => {
    const m = Number(minutes)
    if (!Number.isInteger(m) || m < 0) {
      setSaid({ ok: false, text: "Type whole minutes for the duplicate window" })
      return
    }
    try {
      setGroups(await backend.findDuplicates(m))
    } catch (e) {
      setSaid({ ok: false, text: String(e) })
    }
  }
  const hint = FIX_KINDS.find(([k]) => k === kind)?.[2]
  const n = rows.length
  return (
    <div className="flex flex-col gap-3">
      <form
        aria-label="Bulk correction"
        className="flex flex-col gap-2"
        onSubmit={async (e) => {
          e.preventDefault()
          const fix = fixFrom(kind, value)
          if (typeof fix === "string") {
            setSaid({ ok: false, text: fix })
            return
          }
          try {
            const result = await backend.correctContacts(
              rows.map((r) => r.id),
              fix,
            )
            const text = correctedNote(result)
            setSaid({ ok: result.kind === "saved", text })
            if (result.kind === "saved" && result.changed) onChanged(text)
          } catch (error) {
            setSaid({ ok: false, text: String(error) })
          }
        }}
      >
        <p className="text-sm text-muted">
          {searching
            ? `Applies to the ${n} contacts the search shows.`
            : `Applies to the ${n} contacts the log shows. Search with Ctrl+F first to narrow them.`}{" "}
          Each change is a revision the contact's history lists.
        </p>
        <div className="flex flex-wrap items-end gap-2">
          <label className="flex flex-col gap-1 text-xs text-muted">
            Change
            <select
              aria-label="Change"
              value={kind}
              onChange={(e) => {
                setKind(e.target.value as FixKind)
                setSaid(null)
              }}
              className={cn(FIELD, "font-sans")}
            >
              {FIX_KINDS.map(([k, label]) => (
                <option key={k} value={k}>
                  {label}
                </option>
              ))}
            </select>
          </label>
          <label className="flex flex-1 flex-col gap-1 text-xs text-muted">
            To
            <input aria-label="To" value={value} placeholder={hint} onChange={(e) => setValue(e.target.value)} className={FIELD} />
          </label>
          <Button size="sm" type="submit" disabled={!n}>
            Apply to {n}
          </Button>
        </div>
        {said ? (
          <p role={said.ok ? "status" : "alert"} className={cn("text-xs", said.ok ? "text-muted" : "text-amber")}>
            {said.text}
          </p>
        ) : null}
      </form>
      {lookup && <FillContacts backend={backend} rows={rows} onChanged={onChanged} />}
      <h3 className="text-sm font-medium">Duplicates</h3>
      <div className="flex flex-wrap items-end gap-2">
        <label className="flex flex-col gap-1 text-xs text-muted">
          Same call, band and mode within minutes
          <input aria-label="Duplicate window, minutes" value={minutes} onChange={(e) => setMinutes(e.target.value)} className={cn(FIELD, "w-20")} />
        </label>
        <Button size="sm" variant="outline" onClick={findDupes}>
          Find
        </Button>
      </div>
      {groups === null ? null : groups.length ? (
        <ul aria-label="Duplicates" className="flex max-h-60 flex-col gap-2 overflow-auto text-sm">
          {groups.map((g) => (
            <li key={g[0].id} className="rounded-md border border-line p-2">
              {g.map((r) => (
                <div key={r.id} className="flex items-center justify-between gap-2">
                  <span className="font-mono">
                    {r.call} {r.date} {r.time} {r.band} {r.mode} {r.comment}
                  </span>
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={async () => {
                      try {
                        onDeleted(await backend.deleteContact(r.id))
                        await findDupes()
                      } catch (e) {
                        setSaid({ ok: false, text: String(e) })
                      }
                    }}
                  >
                    Delete
                  </Button>
                </div>
              ))}
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-sm text-muted">No duplicates.</p>
      )}
    </div>
  )
}

/** Correct or delete one saved contact, and read what changed before. */
function ContactPanel({
  backend,
  id,
  profile,
  lookup,
  onSaved,
  onDeleted,
}: {
  backend: Backend
  id: number
  profile: Profile | null
  lookup: boolean
  onSaved: (said: string) => void
  onDeleted: (row: Row) => void
}) {
  const [view, setView] = useState<ContactView | null>(null)
  const [edit, setEdit] = useState<ContactEdit | null>(null)
  const [tab, setTab] = useState(0)
  const [said, setSaid] = useState<{ ok: boolean; text: string; field?: string } | null>(null)
  const load = useCallback(
    () =>
      backend.contact(id).then(
        (v) => {
          setView(v)
          setEdit(v.edit)
        },
        (e) => setSaid({ ok: false, text: String(e) }),
      ),
    [backend, id],
  )
  useEffect(() => {
    load()
  }, [load])
  if (!edit || !view) return <p className="text-sm text-muted">{said?.text ?? "Opening…"}</p>
  return (
    <form
      aria-label="Contact"
      className="flex flex-col gap-3"
      onSubmit={async (e) => {
        e.preventDefault()
        try {
          const result = await backend.editContact(id, edit)
          const text = editedNote(result)
          if (result.kind === "refused") {
            setSaid({ ok: false, text, field: result.problem.field })
            setTab(tabOf(result.problem.field))
            return
          }
          setSaid({ ok: true, text })
          if (result.kind === "saved") {
            onSaved(text)
            load()
          }
        } catch (error) {
          setSaid({ ok: false, text: String(error) })
        }
      }}
    >
      {lookup && looksWhole(view.edit.call) && <CallStation key={view.edit.call} backend={backend} call={view.edit.call} />}
      <CardRequest key={`card-${view.edit.call}`} backend={backend} call={view.edit.call} />
      <div role="group" aria-label="Fields" className="flex gap-1">
        {CONTACT_TABS.map((t, i) => (
          <Button key={t.label} type="button" size="sm" variant={i === tab ? "default" : "outline"} aria-pressed={i === tab} onClick={() => setTab(i)}>{t.label}</Button>
        ))}
        {CONTACT_TABS[tab].label === "My station" && profile && (
          <Button type="button" size="sm" variant="ghost" className="ml-auto" onClick={() => setEdit(withProfile(edit, profileFields(profile)))}>Fill in from my profile</Button>
        )}
      </div>
      <div className="grid max-h-[50vh] grid-cols-3 gap-2 overflow-auto">
        {CONTACT_TABS[tab].fields.map(([name, label]) => (
          <label key={name} className={cn("flex flex-col gap-1 text-xs text-muted", name === "comment" && "col-span-3")}>
            {label}
            {name === "propagation" ? (
              <select
                name="contact-propagation"
                value={edit.propagation}
                aria-invalid={said?.field === name || undefined}
                onChange={(e) => setEdit({ ...edit, propagation: e.target.value })}
                className={cn(FIELD, said?.field === name && "border-amber")}
              >
                <option value="">Not recorded</option>
                {propagationChoices(view.edit.propagation).map(([code, meaning]) => (
                  <option key={code} value={code}>
                    {meaning}
                  </option>
                ))}
              </select>
            ) : (
              <input
                name={`contact-${name}`}
                value={edit[name]}
                aria-invalid={said?.field === name || undefined}
                onChange={(e) => setEdit({ ...edit, [name]: e.target.value })}
                className={cn(FIELD, said?.field === name && "border-amber")}
              />
            )}
          </label>
        ))}
      </div>
      {CONTACT_TABS[tab].label === "Contact" && (view.contest || edit.leftOut) && (
        <label className="flex items-center gap-2 text-xs text-muted">
          <input type="checkbox" name="contact-leftOut" checked={edit.leftOut} onChange={(e) => setEdit({ ...edit, leftOut: e.target.checked })} />
          Leave out of the contest. It stays in the log, brings no points, and is an X-QSO line in Cabrillo
        </label>
      )}
      <div className="flex items-center gap-2">
        <Button size="sm" type="submit">
          Save
        </Button>
        <Button
          size="sm"
          type="button"
          variant="outline"
          onClick={async () => {
            try {
              onDeleted(await backend.deleteContact(id))
            } catch (error) {
              setSaid({ ok: false, text: String(error) })
            }
          }}
        >
          Delete
        </Button>
        {said ? (
          <span role={said.ok ? "status" : "alert"} className={cn("text-xs", said.ok ? "text-muted" : "text-amber")}>
            {said.text}
          </span>
        ) : null}
      </div>
      <ContactClips backend={backend} of={(all) => clipsOf(all, { id, date: view.edit.date })} />
      <h3 className="text-sm font-medium">History</h3>
      {view.history.length ? (
        <ol aria-label="History" className="max-h-40 overflow-auto text-xs">
          {view.history.map((h) => (
            <li key={h.revision} className="mb-1">
              <span className="font-mono text-muted">{h.at} UTC</span> {h.kind === "edit" ? "Edited" : h.kind === "delete" ? "Deleted" : "Restored"}
              {h.changes.length ? (
                <ul className="ml-4 font-mono">
                  {h.changes.map((c) => (
                    <li key={c}>{c}</li>
                  ))}
                </ul>
              ) : null}
            </li>
          ))}
        </ol>
      ) : (
        <p className="text-xs text-muted">Not changed since it was logged.</p>
      )}
    </form>
  )
}

/** Contacts and heard stations in one list, newest first. */
function ActivityPanel({
  backend,
  call,
  station,
  reception,
  onReception,
  keeping,
  problem,
  onContact,
}: {
  backend: Backend
  /** The call on the entry line, which the search starts from. */
  call: string
  /** The operator's own call, which PSK Reporter is asked about. */
  station: string
  /** The call it is asked about by itself, or empty. */
  reception: string
  onReception: (call: string) => void
  keeping: boolean
  problem: string | null
  onContact: (id: number) => void
}) {
  const [query, setQuery] = useState(call ? `call:${call}` : "")
  const [rows, setRows] = useState<ActivityRow[]>([])
  const [armed, setArmed] = useState(false)
  const [said, setSaid] = useState("")
  const [kind, setKind] = useState("")
  const load = useMemo(() => historySearch((q) => backend.activity(q, kind), setRows, setSaid), [backend, kind])
  useEffect(() => {
    setArmed(false)
    load(query)
  }, [load, query])
  const [clips, setClips] = useState<Clip[]>([])
  useEffect(() => {
    backend.voiceClips().then(setClips, () => {})
  }, [backend])
  const [playback, setPlayback] = useState(false)
  const heard = rows.filter((r) => r.contact === null).length
  const shown = useMemo(() => withClips(rows, clips, query).filter((r) => isKind(r, kind)), [rows, clips, query, kind])
  const [mine, setMine] = useState(station)
  const [asking, setAsking] = useState(false)
  const fetchDay = async (side: "by" | "of") => {
    const asked = mine.trim().toUpperCase()
    setAsking(true)
    setSaid("Asking PSK Reporter…")
    try {
      setSaid(fetchedText(asked, side, await backend.fetchReception(asked, side)))
      await load(query)
    } catch (error) {
      setSaid(String(error))
    }
    setAsking(false)
  }
  if (playback) return (
    <div className="flex flex-col items-start gap-3 [&>section]:w-full">
      <Button size="sm" variant="outline" onClick={() => setPlayback(false)}>Back to the list</Button>
      <Playback backend={backend} field={cn(FIELD, "font-sans")} />
    </div>
  )
  return (
    <section className="flex flex-col gap-3">
      <div className="flex gap-2">
        <input
          aria-label="Search activity"
          className={cn(FIELD, "min-w-0 flex-1 font-sans")}
          placeholder="call:K1ABC band:20m date:2026-12-17 utc:19:44"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <select aria-label="Show" className={cn(FIELD, "font-sans")} value={kind} onChange={(e) => setKind(e.target.value)}>
          {KINDS.map((k) => <option key={k.id} value={k.id}>{k.name}</option>)}
        </select>
        <Button size="sm" variant="outline" onClick={() => setPlayback(true)}>Play back…</Button>
      </div>
      <p className="text-xs text-muted">
        {keeping
          ? "Spotted stations, messages to and from you, where the radio stayed, equipment events and file transfers are kept for 90 days."
          : "Spotted stations, messages, frequencies, equipment events and file transfers are not being kept. Turn that on in Settings under Spots."}{" "}
        They are reports, not contacts.
      </p>
      <div role="group" aria-label="PSK Reporter" className="flex flex-wrap items-center gap-2 text-xs text-muted">
        <label className="flex items-center gap-2">PSK Reporter, for
          <input className={cn(FIELD, "h-7 w-28 uppercase")} autoComplete="off" spellCheck={false} maxLength={20} value={mine} onChange={(e) => setMine(e.target.value)} />
        </label>
        <Button size="sm" variant="outline" disabled={asking || !mine.trim()} onClick={() => fetchDay("by")}>Stations I heard</Button>
        <Button size="sm" variant="outline" disabled={asking || !mine.trim()} onClick={() => fetchDay("of")}>Who heard me</Button>
        <label className="flex items-center gap-2"><input type="checkbox" checked={reception !== ""} disabled={!reception && !mine.trim()} onChange={(e) => onReception(e.target.checked ? mine.trim().toUpperCase() : "")} />Ask for both every 30 minutes{reception && ` for ${reception}`}</label>
      </div>
      {problem && <p role="alert" className="text-xs text-amber">Not kept: {problem}</p>}
      {shown.length === 0 ? (
        <p className="py-4 text-sm text-muted">Nothing found.</p>
      ) : (
        <div className="max-h-[50vh] overflow-auto">
          <table aria-label="Activity" className="w-full border-collapse text-sm">
            <thead className="sticky top-0 bg-panel text-left text-xs text-muted">
              <tr>
                {["UTC", "", "Call", "MHz", "Mode", "Reported by", "Comment"].map((h, i) => (
                  <th key={i} scope="col" className="px-2 py-1 font-medium">
                    {h || <span className="sr-only">Kind</span>}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {shown.map((r, i) => (
                <tr key={r.contact ?? `heard-${i}`} className="border-t border-line">
                  <td className="whitespace-nowrap px-2 py-1 font-mono text-xs">{stayText(r.since, r.at)}</td>
                  <td className="px-2 py-1 text-xs">
                    {r.contact === null ? kindOf(r) : <Button size="sm" variant="outline" onClick={() => onContact(r.contact!)}>{kindOf(r)}</Button>}
                  </td>
                  <td className="px-2 py-1 font-mono font-medium">{r.call}</td>
                  <td className="px-2 py-1 font-mono">{r.mhz ? evenMhz(r.mhz) : r.band}</td>
                  <td className="px-2 py-1 font-mono">{r.mode}</td>
                  <td className="px-2 py-1 text-xs">{r.heardBy}</td>
                  <td className="px-2 py-1">{r.comment}{r.clips.map((c) => <Button key={c.id} size="sm" variant="ghost" aria-label={`Hear ${clipLine(c)}`} onClick={() => backend.voicePlay({ kind: "clip", id: c.id }).catch((e) => setSaid(String(e)))}>Hear {Math.round(c.seconds)} s</Button>)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <div className="flex items-center gap-2">
        <Button
          size="sm"
          variant="outline"
          disabled={heard === 0}
          onClick={async () => {
            if (!armed) return setArmed(true)
            setArmed(false)
            try {
              const gone = await backend.forgetHeard(query, kind)
              setSaid(`Deleted ${gone} ${gone === 1 ? "report" : "reports"}. The log is unchanged.`)
              await load(query)
            } catch (error) {
              setSaid(String(error))
            }
          }}
        >
          {armed ? "Press again to delete" : query.trim() || kind ? "Delete the reports shown by this search" : "Delete all reports"}
        </Button>
        <span role="status" className="text-xs text-muted">{said}</span>
      </div>
    </section>
  )
}

/** The satellite's name and downlink. The top bar's frequency is the uplink. */
function SatelliteFields({ name, downHz, problem, overhead, onKeyDown, onChange }: {
  name: string
  downHz: number | null
  problem?: string
  overhead: string[]
  onKeyDown: (event: ReactKeyboardEvent<HTMLInputElement>) => void
  onChange: (next: { satellite?: string; downHz?: number | null }) => void
}) {
  const [text, setText] = useState(() => formatFrequency(downHz))
  // A parked contact brings its own downlink.
  useEffect(() => {
    if (parseFrequency(text) !== downHz) setText(formatFrequency(downHz))
  }, [downHz])
  const unread = text.trim() !== "" && parseFrequency(text) === null
  return (
    <div className="mt-2 flex flex-wrap items-end gap-2">
      <label className="flex w-40 flex-col gap-1 text-xs text-muted">
        Satellite
        <input name="satellite" autoComplete="off" spellCheck={false} value={name} placeholder="AO-7"
          aria-invalid={problem ? true : undefined} className={cn(FIELD, "uppercase")} onKeyDown={onKeyDown}
          onChange={(e) => onChange({ satellite: e.target.value.toUpperCase() })} />
      </label>
      <label className="flex w-32 flex-col gap-1 text-xs text-muted">
        Downlink MHz
        <input name="downlink" autoComplete="off" value={text} aria-invalid={unread || undefined} className={FIELD} onKeyDown={onKeyDown}
          onChange={(e) => {
            setText(e.target.value)
            onChange({ downHz: parseFrequency(e.target.value) })
          }} />
      </label>
      {/* Offered only while the name is empty, so it never replaces one. */}
      {!name.trim() && overhead.length > 0 && (
        <div role="group" aria-label="Satellites up now" className="flex flex-wrap items-center gap-1 pb-0.5">
          <span className="text-xs text-muted">Up now</span>
          {overhead.map((up) => (
            <Button key={up} size="sm" variant="outline" onClick={() => onChange({ satellite: up })}>{up}</Button>
          ))}
        </div>
      )}
      <p className="py-1 text-xs text-muted">
        {unread ? "The downlink is not a frequency and will not be logged." : "MHz at the top is your uplink."}
      </p>
    </div>
  )
}
