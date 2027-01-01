// What the page can ask the logbook. In the window every call goes to the
// Rust shell, which answers through the logbook thread. Opened in a plain
// browser (the dev server or the UI tests) the page uses a preview log that
// lives in memory and says so on screen.

import type { RecordingEntry } from "@fathom/ui/recordings"
import type { SpotAsked, SpotStanding } from "./contest-spots.ts"
import type { LogLines, RadioChoices, StationIdentity, UpdateView } from "@fathom/ui"

import type { Clip, Play, VoiceEdit, VoiceMessage, VoiceProfile, VoiceView } from "./voice.ts"
import type { Counted } from "./counted.ts"
import type { AppFacts } from "./support.ts"
import type { BusView, ClusterLink, Decode, SpotRow } from "./bus.ts"
import type { LogColumn, Sort } from "./sorting.ts"
import type { ScriptView } from "./roster.ts"
import type { ModeGroup } from "./bus.ts"
import type { Hunt, OwnHunt } from "./rules.ts"
import type { EntryFields } from "./entry.ts"
import type { OperatorTotal } from "./operator.ts"
import type { LogTotals } from "./heardlist.ts"
import type { MessageKind } from "./messages.ts"
import type { PracticeDesk, PracticeSeed } from "./practice-desk.ts"
export type { MessagePhase } from "./bus.ts"

export type Problem = { field: string; message: string }

export type Row = {
  grid?: string | null
  confirmations?: QslSource[]
  id: number
  date: string
  time: string
  call: string
  band: string
  mode: string
  mhz: string
  rstSent: string
  rstRcvd: string
  exchangeSent: string
  exchangeRcvd: string
  theirRef: string
  myRef: string
  comment: string
  /** The satellite's name, `SAT` when the record does not name it, or empty. */
  satellite?: string
  /** What a confirmation would be the first for, such as `state VT`. */
  wants?: string[]
}

/** What does not count, oldest first, and what the rule can be set to. */
export type CountedView = { total: number; excluded: number; rows: { why: string; row: Row }[]; stations: string[]; grids: string[] }

/** A contact with a station on a summit. `again` means the summit was already worked that UTC day. */
export type ChaseRow = { row: Row; summit: string; own: string; again: boolean; note: string }
/** One reviewed line of the chaser file. */
export type ChaseLine = { id: number; summit: string; own: string; note: string }

/** A listed place near the operator. `days` it was activated and contacts `worked` there, by the log. */
export type NearRow = Place & { lat: number; lon: number; km: number; days: number; worked: number }
export type NearView = { rows: NearRow[]; more: boolean }

/** A station for the waterfalls of the other apps, as `band_markers` of the station API has it. */
export type BandMarker = { call: string; freq_hz: number; mode?: string; heard_ms: number; sources: string[]; standing?: string; note?: string }

/** Which activation: a place, a UTC day such as `2026-12-17` and the station call, empty when the contacts name none. */
export type OutingId = { date: string; reference: string; call: string }
/** An activation as the log has it. `counted` leaves out repeats on a band and mode. */
export type Outing = OutingId & {
  name: string | null
  summit: boolean
  contacts: number
  counted: number
  stations: number
  /** Counted contacts with stations at a park or summit. */
  both: number
  bands: string[]
  modes: string[]
  first: string
  last: string
  bestHour: number
  timesMs: number[]
}

/** What a contact on the entry line would add to the contest. */
export type ContestCheck = {
  points: number
  newMultiplier: boolean
  /** The band-change limit logging would break. A warning: the contact still logs. */
  bandChange?: string | null
  /** What is missing or wrong in the received exchange. Enter asks before logging. */
  exchange?: string | null
  /** Why the contact counts for nothing, or has no points yet. */
  notCounted?: string | null
}

/** A band-change limit for some Cabrillo CATEGORY-OPERATOR values, or for all when `categories` is empty. */
export type BandChangeLimit = { categories: string[]; /** CATEGORY-TRANSMITTER values. Empty binds any number. */ transmitters?: string[]; perHour?: number | null; minutesOnBand?: number | null }

/** In a contest, `dupe` is the contest's: the same call, band and mode anywhere in the session. */
export type Check = { band: string | null; dupe: Row | null; problems: Problem[]; ready: boolean; contest: ContestCheck | null }

export type PlacePoints = { sameCountry: number; sameContinent: number; otherContinent: number; northAmerica: number | null }
export type Multiplier = "none" | "dxcc" | "state" | "grid" | "county" | "us-county" | "exchange" | "country" | "zone" | "section" | "location" | "prefix" | "list" | "field" | "subsquare" | "own-grid" | "itu" | "call" | "area" | "first-area" | "continent" | "last-character" | "area-character" | "region"

/** When a rule of a contest applies: everything it names must hold. The logbook judges it. */
export type Condition = {
  mine?: string[]; theirs?: string[]; myContinents?: string[]; theirContinents?: string[]
  country?: "same" | "other"; continent?: "same" | "other"; exchange?: "same" | "other"; sameWord?: string[]
  prefixes?: string[]; area?: "same" | "other"; portable?: boolean; myPortable?: boolean
  sent?: string[]; received?: string[]; bands?: string[]; modes?: string[]; onlyModes?: string[]; atSea?: boolean; satellite?: boolean; calls?: string[]; areas?: string[]; signs?: string[]; endings?: string[]; months?: number[]; days?: string[]; /** Metres. */ nearer?: number; hours?: { from: string; until: string }[]; not?: Condition; any?: Condition[]
}

/** Points by the distance between two grid squares. */
export type DistancePoints = { perKm: number; base?: number; least?: number; most?: number; round?: "up" | "down" | "nearest"; times?: number; /** What it is divided by at the end. */ over?: number; /** The radius of the Earth in meters. */ radius?: number; six?: boolean; /** Where a point starts to take more kilometres. */ beyond?: { km: number; perKm: number }; roundLast?: boolean; /** Kilometers and the points up to them, in place of `perKm`. */ table?: [number, number][] }
export type ScoreRule = { when?: Condition; points?: number; distance?: DistancePoints; degrees?: boolean; clocks?: boolean; tens?: boolean; lastNumber?: boolean; /** Points besides those of `perNumber`. */ besides?: number; /** The report is the number when the exchange has none. */ orReport?: boolean; /** Points for each unit of the number received. */ perNumber?: number }

/** One part of an exchange, and the other forms it may take. */
export type ExchangePart = {
  kind: "class" | "section" | "zone" | "serial" | "precedence" | "check" | "name" | "location" | "list" | "grid" | "itu" | "power" | "word" | "coordinates"
  letters?: string; also?: string[]; list?: string[]; name?: string; or?: ExchangePart[]; optional?: boolean; local?: boolean; blank?: string
}
export type MultiplierRule = { kind: Multiplier; per: MultiplierScope; bandsRequired?: number; list?: string[]; name?: string; when?: Condition; worth?: number; categories?: string[]; perPlace?: boolean; most?: number; firstLetter?: boolean; factor?: boolean; /** Points each one adds, in place of multiplying. */ bonus?: number; /** How many contacts bring each one. */ times?: number; /** How many different ones make one. */ group?: number; roundUp?: boolean; /** Words that differ in the last letter make one. */ pairs?: boolean; /** What the entrant sends counts too. */ own?: boolean; /** Lists that name the parts of a country by the call. */ regions?: Record<string, string[]> }

/** Something an entrant may claim, what it is worth and how often at most. */
export type Claim = { name: string; value: number; most: number; /** What the value is divided by. */ over?: number; /** What every contact is worth with it. */ points?: number; /** The value is added to the multipliers. */ multiplier?: boolean }

/** When a contest runs: from `start` UTC, `days` from a Saturday of `month`, or on the same `day` of it, or on one announced `date`, or each week on a `weekday` (the `week`th of the `months` alone), for `hours` and `minutes`. */
export type ContestDates = { local?: boolean; month?: number; saturday?: "1" | "2" | "3" | "4" | "last" | "last-full"; days?: number; day?: number; date?: string; weekday?: "monday" | "tuesday" | "wednesday" | "thursday" | "friday" | "saturday" | "sunday"; week?: number; months?: number[]; start: string; hours: number; minutes?: number }

/** What the entrant claims, by the names in the definition. */
export type Claims = { power: string | null; objectives: string[]; bonuses: Record<string, number>; /** Whether what the definition's `stretch` names is so. */ stretch?: boolean }

/** Where a multiplier counts again: once in the contest, on each band or in each mode group. */
export type MultiplierScope = "contest" | "band" | "mode" | "band-mode" | "slot" | "band-slot" | "band-mode-slot"

/**
 * A contest's rules from a definition file (docs/contest-definitions.md).
 * `points` is keyed by Cabrillo mode group: CW, PH, FM, RY or DG.
 */
export type ContestDefinition = {
  id: string
  name: string | null
  exchange: string[]
  pointsPerQso: number
  zonePoints?: number[][]
  doubleDxBands?: string[]
  multiplyByQsos?: boolean
  /** Every point counts below zero. Points and bonuses have no sign, and the total has one. */
  negative?: boolean
  fixedBonus?: number
  points: Record<string, number>
  multipliers: MultiplierRule[]
  dupe: "band-mode" | "band-adif" | "band" | "band-digital" | "contest" | "satellite"
  rover: boolean
  offMinutes: number | null
  bandChanges: BandChangeLimit[]
  /** CATEGORY-TRANSMITTER values whose serial numbers count up on each band by itself. */
  serialPerBand?: string[]
  slotMinutes?: number
  slotStart?: string
  /** Minutes after which a station counts again. */
  againMinutes?: number
  /** A station counts again after one contact between. */
  againAfterAnother?: boolean
  /** A station counts again once either of the two has moved this many kilometres. */
  movedKm?: number
  /** Which calls are one station, for repeats. */
  sameStation?: "call" | "plain" | "british"
  /** The sponsor takes the log as EDI files. */
  edi?: boolean
  /** Which running of the sponsor's rules this follows. */
  rules: string | null
  /** The parts of the exchange, for checking a typed one. */
  parts: ExchangePart[]
  report: boolean
  placePoints: PlacePoints | null
  /** Points by place on some bands, in place of `placePoints` there. */
  bandPoints: { bands: string[]; points: PlacePoints }[]
  bands: string[]
  modes: string[]
  notModes: string[]
  onlyModes?: string[]
  threeModes: boolean
  /** Words the exchange is read against, by the name of the list. */
  lists?: Record<string, string[]>
  /** Points by condition; the first that holds gives them. */
  scoring?: ScoreRule[]
  counts?: Condition[]
  countsNote?: string
  theirPlace?: string[]
  /** Any station may count again from another of its places, not only one signing portable or mobile. */
  everyPlace?: boolean
  /** RTTY and digital are one mode group with CW. */
  digitalAsCw?: boolean
  /** The letters of a mode in the Cabrillo file, such as `PS` for `PSK`. */
  cabrilloModes?: Record<string, string>
  /** Hours from the first contact, for an entry its name fits. */
  stretch?: { name: string; hours: number } | null
  /** Hours between two periods in which contacts do not count. */
  pauses?: { day: string; hours: { from: string; until: string } }[]
  /** A station may be worked again after each pause. */
  againAfterPause?: boolean
  /** The score is the sum of the scores of the bands. */
  bandSums?: boolean
  /** Parts scored by themselves and added. */
  sums?: Condition[]
  /** Only this many of the parts count, the best ones. */
  bestSums?: number
  /** Only the points of this many UTC days count, the best ones. */
  bestDays?: number
  /** Bands that count as one band, in any mode. */
  bandsAsOne?: string[]
  /** Points more for a station already worked on the band in another mode. */
  secondMode?: number
  /** Stations that bring points of their own at the end. */
  bonusStations?: { calls?: string[]; received?: string[]; points: number; per?: MultiplierScope; perQso?: boolean; bands?: string[] }[]
  mostMultipliers?: number
  leastMultipliers?: number
  cabrillo?: string
  dates: ContestDates[]
  onTime: { categories: string[]; overlays?: string[]; hours: number }[]
  power: Claim[]
  objectives: Claim[]
  bonuses: Claim[]
  /** Reports of contacts passed on: the most between two stations, and the continent that takes them. */
  qtc?: { most: number; to?: string }
}

/** One reported contact, `1307 DA1AA 431`. */
export type QtcLine = { time: string; call: string; number: string }

/** Reports passed on at one time. `number` is the 3 of `QTC 3/7`. */
export type QtcSeries = {
  id: number
  contestId: string
  call: string
  sent: boolean
  date: string
  time: string
  freqHz: number | null
  band: string | null
  mode: string
  number: number
  lines: QtcLine[]
}

/** Where the entry stands with QTCs, and with one station. */
export type QtcView = {
  /** How many more go to or come from the station. */
  left: number
  /** The number of the next series sent. */
  next: number
  offer: QtcLine[]
  noSending: string | null
  noTaking: string | null
  /** The newest first. */
  series: QtcSeries[]
}

/** A series as it is typed. `id` is 0 for a new one. */
export type QtcEntry = { id: number; call: string; sent: boolean; freqHz: number | null; mode: string; number: number; lines: string }

/**
 * The contest the entry line logs into. Its contacts carry `id` as `CONTEST_ID`;
 * the session is those from `since` on and before `until`, each a UTC day
 * (`2027-01-23`) or a day and a time (`2027-01-23T16:00`).
 */
export type ContestSetup = {
  id: string
  points: number
  multiplier: Multiplier
  since: string | null
  /** The contest's shortest off period in minutes, for on time. Absent or null: no rule. */
  offMinutes?: number | null
  /** Rules loaded from a file. When set they replace `points` and `multiplier`. */
  definition?: ContestDefinition | null
  /** The entry's Cabrillo CATEGORY-OPERATOR, which picks the definition's band-change limits. */
  category?: string | null
  /** The entry's Cabrillo CATEGORY-TRANSMITTER, which picks limits and how serial numbers count. */
  transmitters?: string | null
  /** The entry's Cabrillo CATEGORY-STATION, such as ROVER. */
  station?: string | null
  /** The entry's Cabrillo CATEGORY-OVERLAY, which picks a limit of the time on the air. */
  overlay?: string | null
  /** Which of the entry's two transmitters this computer logs for. */
  transmitter?: 0 | 1 | null
  until?: string | null
  claims?: Claims
  /** The contacts to reach by the end. */
  goal?: number | null
  /** The exchange sent with every contact. `#` stands for the next serial number. */
  sentExchange?: string
}

/** How telling the live scoreboard went. `stop`: the same would come back again. */
export type Posted = { ok: boolean; said: string; stop: boolean }

/** Rate and time readouts. Dupes count: they were time on the air. */
export type ContestRates = {
  last10: number
  last60: number
  /** `2026-12-17 19`, oldest first. */
  byHour: { hour: string; qsos: number }[]
  onMinutes: number | null
  offPeriods: number
  bandChanges: number
}

export type ContestView = { qsos: number; dupes: number; points: number; /** QTCs that count, a point each beside `points`. */ qtcs?: number; multipliers: number; total: number; rates: ContestRates
  /** Contacts on a band or in a mode the contest does not have. */
  notCounted?: number
  /** Contacts with no points yet, because their country is not known. */
  unplaced?: number
  /** What power and objectives multiply the score by, and the points added after. */
  factor?: number
  /** What `factor` is divided by. */
  factorOver?: number
  bonus?: number
  /** The most minutes on the air for the entry's category. */
  onLimit?: number | null
  nextSerial?: number | null
  /** The same by band, when every band counts by itself. A band not here starts at 1. */
  nextSerials?: Record<string, number> | null
  /** The exchange received last. */
  lastReceived?: string | null
  byBand?: { band: string; qsos: number; points: number; multipliers: number }[]
}

/** What the operator fills in for an EDI export, by the format's own names, such as `PSect`. */
export type EdiHeader = { fields: Record<string, string>; remarks: string }

/** Cabrillo categories for an export. The call and grid come from the station profile. */
export type CabrilloHeader = {
  categoryOperator: string
  categoryBand: string
  categoryPower: string
  operators: string | null
  /** More header lines by Cabrillo tag, such as LOCATION. Empty ones are left out. */
  more?: Record<string, string>
}

/** What a report of confirmations did. The lists hold the first 100. */
export type ConfirmedView = {
  matched: number
  confirmed: number
  unconfirmed: number
  unread: number
  problems: string[]
  missing: number
  notLogged: string[]
  elsewhere: number
  differs: { row: Row; said: string }[]
}

export type Logged =
  | { kind: "saved"; row: Row }
  | { kind: "dupe"; of: Row }
  | { kind: "refused"; problem: Problem }
  /** The contest exchange looks wrong. Confirming logs it as typed. */
  | { kind: "unsure"; problem: Problem }

/** The correction form for a saved contact. Empty clears a value. */
export type ContactEdit = {
  call: string
  /** `2026-12-17` */
  date: string
  /** `1944` or `194400`, UTC */
  time: string
  /** When empty, `band` gives the band. */
  mhz: string
  band: string
  mode: string
  rstSent: string
  rstRcvd: string
  exchangeSent: string
  exchangeRcvd: string
  name: string
  grid: string
  state: string
  comment: string
  theirRef: string
  myRef: string
  satellite: string
  mhzRx: string
  /** An ADIF propagation mode, or empty. */
  propagation: string
  myGrid: string
  power: string
  myAntenna: string
  myRig: string
  timeOff: string
  qth: string
  county: string
  cqZone: string
  ituZone: string
  iota: string
  stationCall: string
  operator: string
  myName: string
  myCity: string
  myState: string
  myCounty: string
  myCqZone: string
  myItuZone: string
  myIota: string
  /** Left out of its contest, an X-QSO line in Cabrillo. */
  leftOut: boolean
}

export type ChangeKind = "edit" | "delete" | "restore"

/** One recorded change. `changes` reads `COMMENT: a → b`, one per ADIF field. */
export type HistoryRow = { revision: number; kind: ChangeKind; at: string; changes: string[] }

export type ContactView = { id: number; edit: ContactEdit; contest?: string | null; history: HistoryRow[] }

export type Edited = { kind: "saved"; row: Row } | { kind: "unchanged" } | { kind: "refused"; problem: Problem }

/** One correction for many contacts. Empty text clears, except band and mode. */
export type BulkFix =
  | { kind: "band"; band: string }
  | { kind: "mode"; mode: string }
  | { kind: "stationCall"; call: string }
  | { kind: "operator"; call: string }
  | { kind: "myRef"; reference: string }
  | { kind: "shiftTime"; minutes: number }

export type Corrected =
  | { kind: "saved"; changed: number; unchanged: number }
  | { kind: "refused"; problem: Problem; call: string }

/** What a station sent before, offered as a suggestion. */
export type HistoryHint = {
  call: string
  name: string | null
  state: string | null
  grid: string | null
  zone: number | null
  /** The received exchange, when it was not a serial number. */
  exchange: string | null
}

/** Help for the call being typed. Nothing here changes the entry line. */
/** A logging program that is told about new contacts by datagram. */
export interface OtherProgram {
  name: string
  /** `127.0.0.1:2333`, on this computer or the local network. */
  address: string
  form: "adif" | "wsjtx" | "dxkeeper" | "n3fjp"
  takes: "all" | "contest" | "other"
  on: boolean
  fromWsjtx: boolean
  fromContestLog: boolean
}

/** Each station once on a band and mode. */
export type Around = { grid: string; atMs: number; stations: { band: string; mode: string; call: string }[] }

/** Reports taken in from PSK Reporter, and when the oldest was heard, or 0. */
export interface Fetched {
  reports: number
  oldestMs: number
}

export type PhoneService = "pushover" | "ntfy"
/** Which feeds' alerts may start something outside the window. */
export type AlertFeeds = { cluster: boolean; suite: boolean; parks: boolean }
/** A visit to a park that an activator announced. Times are UTC in ms. */
export interface PlannedPark { call: string; reference: string; name: string; area: string; startMs: number; endMs: number; frequencies: string; comment: string }
export interface FloraView { on: boolean; fetchedMs: number; problem: string }
export interface ParksView { on: boolean; fetchedMs: number; problem: string; planned: PlannedPark[] }
export interface PhoneView extends AlertFeeds {
  service: PhoneService
  on: boolean
  /** An account is in the password store. */
  saved: boolean
  sent: number
  waiting: number
  problem: string
}
/** Pushover: application token, user key, device. ntfy: access token, topic, server. */
export type PhoneAccount = { token: string; to: string; place: string }

export type ListKind = "lotw" | "eqsl" | "clublog" | "parks" | "summits" | "us" | "canada" | "zips" | "hunted"
/** A list kept for use offline. All but `hunted` are public. */
export interface ListView {
  kind: ListKind
  rows: number
  /** When it was fetched, or 0. */
  fetchedMs: number
  /** Fetched again each week. */
  fresh: boolean
  busy: boolean
  problem: string
}

/** What the lists say of a call. */
export interface Member {
  /** The last upload to LoTW, `2026-12-01`. */
  lotw: string | null
  /** In eQSL's Authenticity Guaranteed list. */
  eqsl: boolean
  /** The last upload to Club Log. */
  clublog: string | null
  /** Takes requests for cards through Club Log. */
  oqrs: boolean
}

/** A park or summit, by the lists. */
export interface Place {
  reference: string
  name: string
  area: string
  grid: string | null
  altM: number | null
  points: number | null
  bonus: number | null
  activations: number | null
  /** Contacts the park site credits the operator with. */
  hunted: number | null
  closed: boolean
}

/** Listening to N1MM Logger+ on this computer. */
export interface ContestLogSettings {
  on: boolean
  port: number
  /** Use its frequency and mode while the station has no radio. */
  radio: boolean
}

export interface ContestLogView extends ContestLogSettings {
  /** When anything was last heard, or 0. */
  heardMs: number
  station: string
  contacts: number
  problem: string
}

/** Following the radio of another logging program. */
export interface RadioHolderSettings {
  on: boolean
  kind: "n3fjp" | "commander"
  address: string
  /** A spot the operator picks may tune it. */
  tune: boolean
  /** The spot's call goes into its entry box too. */
  fill: boolean
  /** Contacts entered there are stored here. */
  contacts: boolean
}

export interface RadioHolderView extends RadioHolderSettings {
  connected: boolean
  program: string
  /** 0 when it has no radio. */
  freqHz: number
  stored: number
  problem: string
}

export interface ProgramView extends OtherProgram {
  /** Since the start. Nothing says that they arrived. */
  sent: number
  problem: string
}

export type LookupSource = "qrz" | "hamqth" | "callook" | "lists" | "log"

export interface LookupSettings {
  order: Exclude<LookupSource, "lists" | "log">[]
  on: LookupSource[]
  user: string
  saved: LookupSource[]
  /** Look a call up when the cursor leaves the call box. */
  auto: boolean
  fill: boolean
  fillGrid: boolean
  /** Calls with a kept answer. */
  kept: number
  note: string
}

/** Who a call belongs to, and which source each part came from. */
export interface FoundStation {
  call: string
  station: {
    name: string
    qth: string
    state: string
    county: string
    /** The counties the address could be in, when it could be in several. */
    counties?: string[]
    country: string
    grid: string
    /** The grid was worked out from an address. */
    about: boolean
    iota: string
    address: string[]
    class: string
    qslVia: string
    lotw: boolean | null
    eqsl: boolean | null
    card: boolean | null
    /** Minutes ahead of UTC, without summer time. */
    offset: number | null
    position: string
  }
  from: Record<string, LookupSource>
  /** The call has a stroke, so the place is only where it is at home. */
  home: boolean
  askedMs: number
  problems: string[]
}

export type CallAids = {
  matches: string[]
  neighbours: string[]
  history: HistoryHint | null
  /** Where the call is, from the operator's country file. */
  country: CountryHint | null
  /** Set for a station at sea or in the air, which is in no entity. */
  mobile: string | null
}

export type CountryHint = {
  entity: string
  prefix: string
  continent: string
  cqZone: number
  ituZone: number
  newEntity: boolean
  newZone: boolean
}

/** What the chosen country file has. Only `cty.csv` has the DXCC numbers. */
export type CountryFile = { prefixes: number; numbers: boolean }

/** One year of the CQ DX Marathon: all modes first, then each group. */
export type MarathonYear = {
  year: number
  scores: { name: string; countries: number; zones: number; score: number }[]
}

/** How many calls each chosen file gave. */
export type CallFiles = { checkPartial: number | null; callHistory: number | null }

/** One computer's version of a contact that was changed differently elsewhere. */
export type ConflictSide = {
  version: string
  /** The version this log shows now. */
  shown: boolean
  deleted: boolean
  row: Row
  station: string | null
}

export type Conflict = {
  contact: string
  sides: ConflictSide[]
  /** ADIF fields that are not the same on every side, with one value a side. */
  differences: { name: string; values: (string | null)[] }[]
}

/** Contacts shared with other field computers under one activation key. */
export type SharedLog = { shared: number; conflicts: Conflict[] }

export type QslRoute = "bureau" | "direct" | "manager" | "electronic"

/** What became of a function-key message. */
export type MessageSent =
  | { kind: "sent"; requestId: string }
  | { kind: "noStation" }
  | { kind: "oldStation" }
  | { kind: "refused"; problem: string }

export type SyncTarget = "lotw" | "qrz" | "club_log" | "eqsl" | "hrdlog"

/** The services the Logger reaches itself. */
export type ServiceTarget = "qrz" | "club_log" | "eqsl" | "hrdlog"

/** Who a service knows the operator as. Its secret never comes to the page. */
export type AccountView = {
  target: ServiceTarget | "lotw"
  call: string
  nickname: string
  /** Whether the system's password store holds the secret. */
  saved: boolean
  /** Accounts for contacts made as other calls. */
  others?: { call: string }[]
  /** When confirmations were last fetched, or 0, and why the last try failed. */
  fetchedMs: number
  problem: string
}

/** One upload target in the Sync settings. Every target starts off. */
/** A contact a target does not have yet. */
export type Unsent = {
  call: string
  /** `20261220` */
  date: string
  time: string
  band: string
  mode: string
  station: string
  state: "pending" | "in_flight" | "retry_wait" | "failed"
  error: string | null
}

/** A target that sends by itself, and why it has stopped, or empty. */
export type AutoSend = { target: SyncTarget; held: string }

export type TargetView = {
  target: SyncTarget
  name: string
  /** What the target takes, such as every contact. */
  takes: string
  on: boolean
  /** Waiting to be sent, including those waiting to retry. */
  waiting: number
  sent: number
  failed: number
  /** Held until the operator resolves them. */
  conflicts: number
  lastError: string | null
}

/** One card to print: a station, its manager, the route and its contacts. */
export type CardView = { call: string; via: string | null; route: QslRoute; rows: Row[] }

/** The logbook adds today's UTC date to sent and received. */
export type QslAction =
  | { kind: "queue"; route: QslRoute }
  | { kind: "unqueue" }
  | { kind: "sent" }
  | { kind: "received"; route: QslRoute }

export type Profile = {
  call: string
  grid: string | null
  powerW: number | null
  activity: string | null
  operator: string | null
  antenna: string | null
  rig: string | null
}

export type QslSource = "card" | "lotw" | "eqsl"

/** One line of the award dashboard. `confirmed` is null where QSLs do not apply. */
/** `granted` counts slots a sponsor's credit report granted (`CREDIT_GRANTED`); null where ADIF names no credit. */
export type AwardRow = { name: string; worked: number; confirmed: number | null; granted: number | null; total: number | null }

/** The awards whose parts can be listed one by one. */
export type SlotAward = "dxcc" | "was" | "waz" | "ituz" | "continents" | "provinces" | "counties" | "prefixes" | "grids" | "iota" | "parks" | "summits" | "usgrids"

/** One contact and the distance between the middles of both grids. */
export type Reach = { contact: number | null; call: string; km: number }

/** The whole log, a band or a mode group. `measured` contacts have both grids. */
export type TallyRow = {
  name: string
  contacts: number
  confirmed: number
  stations: number
  farthest: Reach | null
  nearest: Reach | null
  measured: number
}
export type ScorecardView = { total: TallyRow; bands: TallyRow[]; modes: TallyRow[] }

/** One entity, state or zone. A cell is null where it was not worked on that band, else whether it was confirmed. */
export type AwardSlot = { name: string; key: string; worked: boolean; confirmed: boolean; granted: boolean; cells: (boolean | null)[] }

/** `complete` is false when the entities still needed are not known, for want of a country file. */
export type AwardSlots = { bands: string[]; slots: AwardSlot[]; complete: boolean }

/** Worked and confirmed counts in one cell of a breakdown. */
export type AwardCount = { worked: number; confirmed: number | null; granted: number | null }

/** Awards counted per band or per mode group. Columns are only those the log has contacts on. */
export type AwardSplit = { columns: string[]; rows: { name: string; cells: AwardCount[] }[] }

/**
 * The award dashboard: each award over the whole log, VUCC per band from 6 m up
 * (then satellite), and the same awards per band and per mode group.
 */
export type AwardBoard = { rows: AwardRow[]; vucc: AwardRow[]; byBand: AwardSplit; byMode: AwardSplit; fromCalls: number }

export type ProfilePlace = { kind: "home" } | { kind: "parks"; refs: string } | { kind: "summit"; refs: string }

/** A profile change, checked by the logbook. An empty string clears a field. */
export type ProfileEdit = {
  call: string
  operator: string
  grid: string
  power: string
  antenna: string
  rig: string
  place: ProfilePlace
}
/** Which radio position this computer is, and who types when that is not the operator. */
export type Seat = { position: string | null; helper: string | null }

/** `endMs` is null while they are still there. */
export type ShiftRow = { operator: string; helper: string | null; position: string | null; startMs: number; endMs: number | null }

export type Info = { path: string; profile: Profile | null; seat: Seat }

/** What the form shows for a stored profile, or a blank one. */
export function profileFields(p: Profile | null): ProfileEdit {
  const [sig, refs = ""] = (p?.activity ?? "").split(" ")
  return {
    call: p?.call ?? "",
    operator: p?.operator ?? "",
    grid: p?.grid ?? "",
    power: p?.powerW ? String(p.powerW) : "",
    antenna: p?.antenna ?? "",
    rig: p?.rig ?? "",
    place: sig === "POTA" ? { kind: "parks", refs } : sig === "SOTA" ? { kind: "summit", refs } : { kind: "home" },
  }
}

/** One station on one frequency, as someone heard it. */
export type Stay = { call: string; mhz: string; band: string | null; mode: string; source: string; reporter: string; firstMs: number; lastMs: number }
/** `cut` when the day had more than can be shown. */
export type HeardDay = { stays: Stay[]; cut: boolean }

/** A contact, something an app reported, or with neither a station that was only heard. */
export type ActivityRow = {
  contact: number | null
  /** What an app reported, such as `transfer`. */
  happened: string | null
  /** `2026-12-17 1944` UTC: the contact, or when the station was last heard. */
  at: string
  /** When it was first heard, if earlier. */
  since: string | null
  call: string
  mhz: string
  band: string
  mode: string
  heardBy: string
  comment: string
}

/** How this computer shares its log through a folder. */
export type ShareSetup = { keyFile: string; folder: string; label: string; device: string; since: string }

/** What one exchange did, and who holds what. `onlyHere` contacts have not been shown to be on another computer. */
export type ShareView = {
  joined: number
  added: number
  updated: number
  shared: number
  conflicts: number
  onlyHere: number
  computers: { name: string; behind: number }[]
  problems: string[]
}

/** How this computer shares its log over a private network. */
export type LiveSetup = { way: "lead" | "join" | "direct"; keyFile: string | null; address: string; label: string; since: string }

/** A spot on its way to another operator. */
export type PassedSpot = {
  call: string
  freqHz: number
  mode: string
  grid: string | null
  places: { program: string; reference: string }[]
  comment: string
}

/** Where live sharing stands. `onlyHere` contacts were not confirmed by another computer since the program started. */
export type LiveView = {
  state: "open" | "closed" | "waiting" | "joining" | "together" | "behind" | "lost" | "removed"
  problem: string | null
  address: string
  /** The coordinator's certificate, for the operators to compare. */
  fingerprint: string | null
  lead: string
  invitation: { code: string; seconds: number } | null
  asking: { id: string; name: string; from: string }[]
  computers: { id: string; name: string; behind: number | null; heard: number | null; own: boolean }[]
  shared: number
  onlyHere: number
  conflicts: number
  verified: boolean
  /** Goes up when contacts from another computer were saved here. */
  changes: number
  /** Every computer exchanges with every other. There is no coordinator. */
  direct: boolean
  /** Spots that other operators handed to this one. */
  passed: { id: string; from: string; spot: PassedSpot }[]
  /** Where the key that another computer sent is kept. */
  keyFile: string | null
}

export type ScreenShow = "both" | "map" | "spots" | "log" | "write" | "nothing"

/** One spot on another screen, as text. */
export type ScreenLine = { call: string; mhz: string; mode: string; place: string; why: string; heardMs: number }

/** Days on which a place was worked, of the days with any contact there and then. */
export type Days = { worked: number; active: number }
/** How much stronger the first antenna was, in dB: the median of the stations and the middle half of them. */
export type Compared = { band: string; continent: string | null; stations: number; pairs: number; median: number; low: number; high: number }
export type AntennasView = { current: string | null; /** The last used first, with the number of reports. */ known: [string, number][]; rows: Compared[] }
export type ChanceSquare = { west: number; south: number; bands: (Days & { band: string; sure: number })[] }
/** `rough` contacts stand at the middle of their country. */
export type ChanceMap = { hour: number; squares: ChanceSquare[]; counted: number; rough: number }
export type BandChance = { band: string; hours: Days[]; sure: number; heardMe: number; heardMeMin: number | null; heardHere: number; heardHereMin: number | null }
/** Which band to try for a place, the best for this UTC hour first. */
export type ChancesView = {
  place: string
  hour: number
  bands: BandChance[]
  years: { year: number; bands: Record<string, Days> }[]
  counted: number
  there: number
  away: number
  unplaced: number
}

export type PageLog = "nothing" | "log" | "write"

/** The page for other screens. */
export type ScreensView = {
  /** What to open there. */
  address: string
  /** Of the certificate. Null on this computer, where there is none. */
  fingerprint: string | null
  problem: string | null
  invitation: { code: string; seconds: number } | null
  asking: { id: string; name: string; from: string }[]
  screens: { id: string; name: string; show: ScreenShow; here: boolean }[]
}

/** How contacts reach LoTW. TQSL keeps the certificate and its password. */
export type LotwView = {
  /** The station location in TQSL, and the call it signs for. */
  location: string
  call: string
  /** The TQSL program, or null when none was found. */
  found: string | null
  /** Locations for contacts made as other calls. */
  others?: { location: string; call: string }[]
}

/** Another program's log and when it is read. */
export type LogFile = {
  path: string
  name: string
  atStart: boolean
  onConnect: boolean
  onChange: boolean
  toolbar: boolean
  add: boolean
  send: boolean
}
export type LogFileAct = "keep" | "load" | "unload" | "forget" | "add"
export type FileView = LogFile & {
  /** Null while it is not loaded. */
  contacts: number | null
  missing: number
  unread: number
  readMs: number | null
  problem: string | null
  /** The service it is a copy of, and when it was fetched. */
  service: LogbookService | null
  fetchedMs: number | null
}
export type LogbookService = "qrz" | "club_log"
export type FilesView = { files: FileView[]; found: LogFile[]; backup: string | null; backupProblem: string | null; said: string }

/** What a recovery folder holds, read from it. */
export type Recovery = {
  folder: string
  /** Null when its log is missing or damaged. */
  contacts: number | null
  /** Contacts in this computer's log that it lacks. */
  lacks: number
  station: string | null
  countries: boolean
  lists: ListKind[]
  programs: string[]
  damaged: string[]
}
/** `countries` is this computer's copy of the country file, when it took one. */
export type Taken = { said: string; countries: string | null }

/** Steps of NOAA's scales, 0 to 5: radio blackouts, radiation storms, geomagnetic storms. */
export type SkyScales = { day: string; r: number | null; s: number | null; g: number | null }
/** What NOAA last published. A value it did not have is null. */
export type SpaceWeather = {
  /** Solar flux and sunspot number of `day`. */
  flux: number | null
  sunspots: number | null
  day: string | null
  aIndex: number | null
  issued: string | null
  /** For the three hours from each time, oldest first. */
  kp: { from: string; kp: number }[]
  now: SkyScales | null
  next: SkyScales[]
  problems: string[]
  fetchedMs: number
}
/** Strips of level 0 to 2: level, latitude, first and last longitude. */
export type HeardWhere = { reporter: string; grid: string; db: number | null; freqHz: number; band: string; mode: string; atMs: number }
/** The picture is a data address, and says itself when it was taken. */
export type Sun = { view: string; picture: string; fetchedMs: number }
/** What the F2 layer sends back, over the world. */
export interface Usable {
  /** The time the values are for, `2026-12-30T18:05:00Z`. */
  at: string
  /** Tenths of a megahertz in squares of 5 by 2.5 degrees, 72 a row from the south-west: from straight up, and over 3000 km. */
  up: number[]
  far: number[]
  fetchedMs: number
}
/** The weather radar of the contiguous United States. */
export interface Radar {
  /** The time of the picture, `2026-12-30T07:32:00Z`. */
  at: string
  /** Level (0 to 2), then south, north, west and east in tenths of a degree. */
  boxes: [level: number, south: number, north: number, west: number, east: number][]
  fetchedMs: number
}
/** An area of the street map that is kept: its pieces that are here, of those it has. */
export type StreetArea = { id: number; name: string; have: number; of: number; bytes: number }
export type StreetStore = {
  areas: StreetArea[]
  /** Bytes of pieces that were shown and are in no area. */
  shown: number
  going: { name: string; done: number; of: number; bytes: number } | null
}
export type StreetEnd = { id: number; cut: number; stopped: boolean; problem: string | null }
/** Degrees. `east` passes 180 over the date line. */
export type StreetBounds = { south: number; north: number; west: number; east: number }
export type Aurora = { at: string; strips: [level: number, lat: number, west: number, east: number][]; fetchedMs: number }

export type VideoPlayer = { id: string; name: string; model: string; address: string }
export type VideoTv = {
  id: string
  name: string
  /** Null when it does not answer. */
  doing: "starting" | "playing" | "paused" | "stopped" | null
}

/** Lines of the picture and pictures in a second. */
export type VideoShape = { lines: number; rate: number }
export type VideoView = {
  /** One endless MPEG transport stream. */
  stream: string
  /** HTTP Live Streaming. */
  list: string
  watching: number
  problem: string | null
}

export interface Backend {
  /** What the window shows, as a PNG. */
  windowPicture(): Promise<Blob>
  /** Ask where to save the last picture of the window, and do. */
  saveWindowPicture(name: string): Promise<boolean>
  /** True for the in-memory preview, which stores nothing. */
  preview: boolean
  info(): Promise<Info>
  /** Change or start the station profile. Rejects with the reason a value was refused. */
  saveProfile(edit: ProfileEdit): Promise<Info>
  /** Who has logged under the station call, busiest today first. */
  /** The whole log in a few numbers, each what its list holds. */
  logTotals(): Promise<LogTotals>
  operators(): Promise<OperatorTotal[]>
  /** The same for each radio position. */
  positions(): Promise<OperatorTotal[]>
  /** The last people in the seat, newest first. */
  shifts(): Promise<ShiftRow[]>
  /** Say which position this is and who types. Logged contacts stay as they are. */
  sit(seat: Seat): Promise<Info>
  /** Award progress from the whole log, counting confirmations from `sources`. */
  awards(sources: QslSource[]): Promise<AwardBoard>
  /** Contacts, stations and distances for the log, each band and each mode group. */
  scorecard(sources: QslSource[]): Promise<ScorecardView>
  /** Each part of one award, worked or still needed. */
  /** One award's list, for one kind of mode or for all. */
  awardSlots(award: SlotAward, sources: QslSource[], mode?: ModeGroup | ""): Promise<AwardSlots>
  /** The CQ DX Marathon, this year and the four before it. */
  marathon(): Promise<MarathonYear[]>
  /** The readouts for the line, scored against `contest` when one is running. */
  check(line: EntryFields, contest?: ContestSetup | null): Promise<Check>
  /** Log the line, into `contest` when one is running. */
  log(line: EntryFields, confirmDupe: boolean, contest?: ContestSetup | null): Promise<Logged>
  /** The live score of a contest session. */
  contestScore(setup: ContestSetup): Promise<ContestView>
  /** Where the entry stands with QTCs, and with the station `call`. */
  contestQtcs(setup: ContestSetup, call: string): Promise<QtcView>
  saveQtc(setup: ContestSetup, entry: QtcEntry): Promise<string>
  deleteQtc(id: number): Promise<void>
  /** What each spot would bring to the contest, in the order given. */
  /** Reserve the next serial number with the computer that hands them out. Null while the log is not shared. */
  contestSerial(setup: ContestSetup, band: string | null): Promise<number | null>
  contestSpots(setup: ContestSetup, spots: SpotAsked[]): Promise<SpotStanding[]>
  /** Write the session as Cabrillo to a file the operator picks. Null when they cancel. */
  exportCabrillo(setup: ContestSetup, header: CabrilloHeader): Promise<string | null>
  /** Write the session as EDI, one file for each band, beside the file the operator picks. Null when they cancel. */
  exportEdi(setup: ContestSetup, header: EdiHeader): Promise<string | null>
  /** Keep the live scoreboard's password in the system's store. Null forgets it. */
  setScoreboardPassword(password: string | null): Promise<void>
  /** Tell the live scoreboard the score now. `name` is the contest's name there, or empty for the Cabrillo one. */
  postScore(setup: ContestSetup, header: CabrilloHeader, name: string, user: string): Promise<Posted>
  /** Newest first, or the whole result in the order asked for before it is cut short. */
  search(query: string, limit?: number, sort?: Sort<LogColumn>): Promise<Row[]>
  /** A saved contact and its history. Rejects when it is not in the log. */
  contact(id: number): Promise<ContactView>
  /** Save a correction. Fields the form does not show stay as they were. */
  editContact(id: number, edit: ContactEdit): Promise<Edited>
  /** Delete a contact. It can be restored with the same id. */
  deleteContact(id: number): Promise<Row>
  restoreContact(id: number): Promise<Row>
  /** Contacts shared under the activation key in `keyFile`, and their conflicts. */
  sharedContacts(keyFile: string): Promise<SharedLog>
  /** Exchange with the other computers through the shared folder, once. */
  shareLog(setup: ShareSetup): Promise<ShareView>
  /** Start live sharing in place of what ran. Rejects with the reason it cannot. */
  /** Open a window that takes over these settings, with made-up stations and a log of its own that goes with it. */
  startPractice(seed: PracticeSeed): Promise<void>
  /** Set in such a window. */
  practice?: PracticeDesk
  liveStart(setup: LiveSetup): Promise<void>
  liveStop(): Promise<void>
  /** Null while it is off. */
  liveView(): Promise<LiveView | null>
  /** Something was logged: compare now. */
  liveNudge(): Promise<void>
  /** Private addresses of this computer. */
  liveAddresses(): Promise<string[]>
  /** Open a code for one computer, or close the open one. */
  liveInvite(open: boolean): Promise<void>
  liveDecide(id: string, accept: boolean): Promise<void>
  liveRemove(id: string): Promise<void>
  /** Hand a spot to the operator of another computer. Null is the coordinator. */
  livePass(to: string | null, spot: PassedSpot): Promise<void>
  /** The operator is done with a spot that was handed over. */
  livePutAway(id: string): Promise<void>
  /** The fingerprint of whoever answers at an address. Nothing is sent. */
  liveLook(address: string): Promise<string>
  /** Send the code to the computer with this fingerprint. */
  liveJoin(join: { address: string; fingerprint: string; code: string; label: string; direct: boolean }): Promise<void>
  /** Leave the joined log. The contacts stay. */
  liveLeave(direct: boolean): Promise<void>
  /** What the page of the station's paired devices may do with the log. */
  pageLog(): Promise<PageLog>
  pageLogAllow(may: PageLog): Promise<void>
  /** Show the map and the spots on other screens, at this address of this computer. */
  screensStart(address: string): Promise<void>
  /** The radios of this computer, and the one the logger uses. */
  radiosLook(): Promise<RadioChoices>
  /** What the operator wrote on the station panel. Null without a station. */
  stationIdentity(): Promise<StationIdentity | null>
  /** Null is the usual station. */
  radiosChoose(name: string | null): Promise<void>
  screensStop(): Promise<void>
  /** Stream the map as video at this address and port of this computer. `fresh` gives the stream a new address. */
  videoStart(setup: VideoShape, address: string, fresh: boolean): Promise<void>
  /** Private addresses of this computer that a TV can reach. */
  videoAddresses(): Promise<string[]>
  /** TVs on the network of this address. It takes some seconds. */
  videoLook(address: string): Promise<VideoPlayer[]>
  videoPlay(id: string): Promise<void>
  /** The TVs that were told to play. */
  videoTvs(): Promise<VideoTv[]>
  /** Null stops all of them. */
  videoTvStop(id: string | null): Promise<void>
  videoStop(): Promise<void>
  /** Null while it is off. */
  videoView(): Promise<VideoView | null>
  /** A PNG picture of the chosen size, as a data address. */
  videoShow(picture: string): Promise<void>
  /** Null while it is off. */
  screensView(): Promise<ScreensView | null>
  /** This computer alone first, then its private addresses. */
  screensAddresses(): Promise<string[]>
  /** What the screens show from now on. With no `map` the last picture stays. */
  screensShow(map: string | null, spots: ScreenLine[]): Promise<void>
  screensInvite(open: boolean): Promise<void>
  screensDecide(id: string, accept: boolean): Promise<void>
  screensChoose(id: string, show: ScreenShow): Promise<void>
  screensRemove(id: string): Promise<void>
  /** Make an activation key where the operator chooses. Null when they cancel. */
  newActivationKey(): Promise<string | null>
  pickFolder(): Promise<string | null>
  /** Keep one side of a conflict, here and, after a sync, on every computer. Resolves to what is left. */
  resolveConflict(keyFile: string, contact: string, version: string): Promise<SharedLog>
  /** Deleted contacts, most recently deleted first. */
  deletedContacts(): Promise<Row[]>
  syncStatus(): Promise<TargetView[]>
  autoSend(): Promise<AutoSend[]>
  setAutoSend(target: SyncTarget, on: boolean): Promise<AutoSend[]>
  /** What `target` does not have yet, newest first, at most 500. */
  unsent(target: SyncTarget): Promise<Unsent[]>
  /** Write those to an ADIF file. `ids` are for `markSent`. Null when cancelled. */
  exportUnsent(target: SyncTarget): Promise<{ said: string; ids: number[] } | null>
  /** The operator uploaded these another way. */
  markSent(target: SyncTarget, ids: number[]): Promise<TargetView[]>
  /** Switch a target on or off. On queues contacts saved from then on; off keeps the queue. */
  setSyncTarget(target: SyncTarget, on: boolean): Promise<TargetView[]>
  /** Queue every contact the target takes that it has not received as it now is. */
  queueEarlier(target: SyncTarget): Promise<string>
  retryFailed(target: SyncTarget): Promise<TargetView[]>
  lotwSettings(): Promise<LotwView>
  setLotw(location: string, call: string): Promise<LotwView>
  /** The station location for contacts made as another call. An empty one drops it. */
  setLotwPlace(location: string, call: string): Promise<LotwView>
  /** Pick the TQSL program. */
  chooseTqsl(): Promise<LotwView>
  /** Send what waits for LoTW. Says what was sent. */
  sendLotw(): Promise<string>
  serviceAccounts(): Promise<AccountView[]>
  /** An empty secret keeps the one saved for the same call. */
  /** What is known about a call without asking anybody. */
  knownStation(call: string): Promise<FoundStation | null>
  /** Ask the lookup services that are on. `again` skips the kept answers. */
  lookUp(call: string, again: boolean): Promise<FoundStation>
  lookupSettings(): Promise<LookupSettings>
  setLookup(settings: LookupSettings): Promise<LookupSettings>
  /** Save an account, or forget it when `secret` is null. */
  setLookupAccount(source: LookupSource, user: string, secret: string | null): Promise<LookupSettings>
  checkLookup(source: LookupSource): Promise<string>
  clearLookups(): Promise<LookupSettings>
  setAccount(target: AccountView["target"], call: string, nickname: string, secret: string): Promise<AccountView[]>
  forgetAccount(target: AccountView["target"]): Promise<AccountView[]>
  /** The account of another call. A null secret drops it. */
  setOtherAccount(target: AccountView["target"], call: string, secret: string | null): Promise<AccountView[]>
  /** Ask the service whether it knows the account. Sends no contact. */
  checkAccount(target: ServiceTarget): Promise<string>
  sendService(target: ServiceTarget): Promise<string>
  /** Check-partial matches, one-character neighbours and history for a typed call. */
  callAids(typed: string): Promise<CallAids>
  /** Read the operator's files; null forgets one. Rejects naming a file it could not read. */
  loadCallFiles(checkPartial: string | null, callHistory: string | null): Promise<CallFiles>
  /** Read the operator's country file, or forget it. Saved contacts never change. */
  loadCountryFile(file: string | null): Promise<CountryFile | null>
  /** The contest definitions that come with the logbook. */
  builtinContests(): Promise<ContestDefinition[]>
  /** Pick and read a contest definition file; null when the operator cancels. */
  loadContestDefinition(): Promise<ContestDefinition | null>
  /** Ask the operator for a file. Null when they cancel. */
  pickFile(kind: "checkPartial" | "callHistory" | "countries" | "activationKey"): Promise<string | null>
  /** Cards waiting to go out, by `route` when given, at most `perCard` contacts each. */
  qslQueue(route: QslRoute | null, perCard: number): Promise<CardView[]>
  /** Contacts with exactly `call` between two UTC days, either end open. */
  contactsWith(call: string, from: string | null, to: string | null): Promise<Row[]>
  /** Queue, unqueue, or mark cards sent or received, all or none. Resolves to how many changed. */
  markQsl(ids: number[], action: QslAction): Promise<number>
  /** Fill blanks from kept lookup answers. The grid only with the place. */
  fillContacts(ids: number[], place: boolean, grid: boolean): Promise<Corrected>
  /** One correction for every contact in `ids`, all or none. */
  correctContacts(ids: number[], fix: BulkFix): Promise<Corrected>
  /** Groups of contacts with the same call, band and mode within `minutes`. */
  findDuplicates(minutes: number): Promise<Row[][]>
  /** `started` is told once a file is chosen. Null when none is. */
  importAdif(started: () => void): Promise<string | null>
  /** Ask for a downloaded report and read it. Null when none was picked. */
  readConfirmations(source: "lotw" | "eqsl"): Promise<ConfirmedView | null>
  /** Fetch what came in since the last time, or everything. */
  fetchConfirmations(source: "lotw" | "eqsl", all: boolean): Promise<ConfirmedView>
  /** Import a Cabrillo log the operator picks. `digital` is the mode for DG lines. Null when they cancel. */
  importCabrillo(digital: string | null, started: () => void): Promise<string | null>
  exportAdif(): Promise<string | null>
  /** Contacts with summits in a time given in milliseconds, end not included. */
  summitChases(from: number, to: number): Promise<ChaseRow[]>
  exportChases(lines: ChaseLine[]): Promise<string | null>
  /** The listed parks and summits within `km` of the middle of a grid, the nearest first. */
  nearPlaces(grid: string, km: number): Promise<NearView>
  /** From the log and the kept reports of the last day. Asks nobody. */
  bestBands(to: string, season: boolean): Promise<ChancesView>
  /** How often the log has each part of the world at this hour. */
  chanceMap(season: boolean): Promise<ChanceMap>
  /** Say which antenna is in use, or with an empty name that nobody says. It switches nothing. */
  useAntenna(name: string): Promise<void>
  /** Asked while the window is open, which keeps the antenna in use. */
  antennaInUse(): Promise<string | null>
  compareAntennas(first: string, second: string): Promise<AntennasView>
  forgetAntennas(): Promise<void>
  outings(): Promise<Outing[]>
  exportOutings(chosen: OutingId[]): Promise<string | null>
  /** The shared contacts and a list of them. Rejects with who is missing until every computer holds the same. */
  exportFinal(keyFile: string): Promise<string | null>
  /** The station bus as the shell sees it now. */
  busView(): Promise<BusView>
  /** Hear every change to the bus view. Returns a function that stops listening. */
  onBus(listen: (view: BusView) => void): Promise<() => void>
  /** Hear contacts another app handed to the logbook. */
  /** Messages from decoder programs, in batches. */
  onDecodes(listen: (rows: Decode[]) => void): Promise<() => void>
  /** The latest ones, for a page that has just opened. */
  recentDecodes(): Promise<Decode[]>
  onLogged(listen: (said: string) => void): Promise<() => void>
  /** Whether the app keeps off the internet. The shell keeps the choice. */
  isOffline(): Promise<boolean>
  /** What the help page says about this app. */
  facts(): Promise<AppFacts>
  /** Show the log's file in the system's file manager. */
  showLogFile(): Promise<void>
  /** What the app met, for diagnosis. It is not the log of contacts. */
  diagnosis(): Promise<LogLines | null>
  /** Writes to it what the window said. Clean it first. */
  noteDiagnosis(text: string): Promise<void>
  showDataFolder(): Promise<void>
  /** Null when the operator changed their mind. */
  saveReport(text: string): Promise<string | null>
  setOffline(off: boolean): Promise<void>
  onOffline(listen: (off: boolean) => void): Promise<() => void>
  /** Newer versions. Off until the operator turns it on, and each is installed only when they say so. */
  updates: {
    look(): Promise<UpdateView>
    check(): Promise<UpdateView>
    set(on: boolean, test: boolean): Promise<UpdateView>
    skip(version: string): Promise<UpdateView>
    get(version: string): Promise<UpdateView>
    install(version: string): Promise<void>
    open(page: string): Promise<void>
  }
  /** What the daily question brought. */
  onUpdates(show: (view: UpdateView) => void): Promise<() => void>
  /** Show spots from the bus, or stop. Off by default. */
  connectCluster(endpoint: string, login: string, kind: ClusterLink["kind"]): Promise<void>
  disconnectCluster(session: number): Promise<void>
  /** Send the operator's own spots there from now on. */
  postToCluster(session: number): Promise<void>
  postSpot(session: number, call: string, freqHz: number, note: string): Promise<void>
  clearSpots(): Promise<void>
  setBusSpots(on: boolean): Promise<void>
  /** What the spot list marks as needed, and which confirmations count. */
  /** Rejects a rule that cannot be read, and the one before stays. */
  setCounted(counted: Counted): Promise<CountedView>
  scriptStatus(): Promise<ScriptView>
  /** The system asks for the file. The page never names one. */
  chooseScript(): Promise<ScriptView>
  forgetScript(): Promise<ScriptView>
  setScript(on: boolean, feeds: AlertFeeds): Promise<ScriptView>
  runScript(roster: object, test: boolean): Promise<void>
  setHunt(hunt: Hunt, own: OwnHunt[], sources: QslSource[]): Promise<void>
  /** Forget a contact another app asked to open. */
  dropDraft(id: string): Promise<void>
  /** Keep heard stations beside the log, or stop. What was kept stays. */
  setHistory(on: boolean): Promise<void>
  /** Contacts and heard stations for a log search, newest first. */
  activity(query: string, kind?: string): Promise<ActivityRow[]>
  /** The heard stations of the 24 hours from `fromMs`, as they came. */
  heardDay(fromMs: number): Promise<HeardDay>
  /** Keep up to 24 hours from PSK Reporter: what `call` heard (`by`), or who heard it (`of`). */
  fetchReception(call: string, side: "by" | "of"): Promise<Fetched>
  /** What receivers in the square of `grid` heard in the last 15 minutes, from PSK Reporter. Nothing of it is kept. */
  heardAround(grid: string): Promise<Around>
  /** Ask NOAA, or give its last answer while that is new. */
  spaceWeather(): Promise<SpaceWeather>
  aurora(): Promise<Aurora>
  radar(): Promise<Radar>
  usable(): Promise<Usable>
  /** A piece of the street map, or nothing when it is not here and may not be asked for. */
  streetTile(z: number, x: number, y: number): Promise<Uint8Array | null>
  streets(): Promise<StreetStore>
  /** Returns when the download is over. `streets` tells how far it is. */
  keepStreets(name: string, bounds: StreetBounds): Promise<StreetEnd>
  completeStreets(id: number): Promise<StreetEnd>
  stopStreets(): Promise<void>
  /** An area, or with null all that was only shown. */
  forgetStreets(id: number | null): Promise<void>
  /** The newest picture of the sun at one of the wavelengths of `SUN_VIEWS`. */
  sun(view: string): Promise<Sun>
  /** Who heard `call` in the last hour, each with the band, from the kept reports. */
  heardMe(call: string): Promise<[string, string][]>
  /** The DXCC number and band where `call` was heard in the last hour, and by how many stations. */
  heardIn(call: string): Promise<[number, string, number][]>
  /** Who heard `call` in the last minutes and where, newest first, from the kept reports. */
  heardWhere(call: string, minutes: number): Promise<HeardWhere[]>
  phones(): Promise<PhoneView[]>
  /** Stations at parks from the park site, on or off. */
  setParks(on: boolean): Promise<void>
  parksFeed(): Promise<ParksView>
  /** Stations in WWFF areas from the WWFF site, on or off. */
  setFlora(on: boolean): Promise<void>
  floraFeed(): Promise<FloraView>
  setPhone(service: PhoneService, on: boolean, feeds: AlertFeeds): Promise<PhoneView[]>
  setPhoneAccount(service: PhoneService, account: PhoneAccount): Promise<PhoneView[]>
  forgetPhone(service: PhoneService): Promise<PhoneView[]>
  testPhone(service: PhoneService): Promise<PhoneView[]>
  alertPhones(text: string, lines: ({ text: string } & AlertFeeds)[]): Promise<void>
  lists(): Promise<ListView[]>
  fetchList(kind: ListKind): Promise<ListView[]>
  /** The system asks for the file. */
  readList(kind: ListKind): Promise<ListView[]>
  forgetList(kind: ListKind): Promise<ListView[]>
  keepListFresh(kind: ListKind, on: boolean): Promise<ListView[]>
  /** What the lists say of each call. One in no list is left out. */
  members(calls: string[]): Promise<Record<string, Member>>
  place(reference: string): Promise<Place | null>
  /** Open Club Log's page for card requests to `call` in the browser. */
  askForCard(call: string): Promise<void>
  /** The names the operator's own lists have for parks and summits. */
  placeNames(references: string[]): Promise<Record<string, string>>
  /** Delete the heard stations a search finds, never contacts. Resolves to how many went. */
  forgetHeard(query: string, kind?: string): Promise<number>
  /**
   * Ctrl+Enter on a spot. `sent`: the station tunes the radio. `copied`: no
   * radio to tune, so the page copies the frequency into the entry line.
   */
  /** `target` is for the station's radio. Another program gets the spot as it is. */
  /** Tune a radio beside the one that the logger uses. False when it is gone. */
  tuneOther(radio: string, spot: SpotRow, target: { freqHz: number; mode: string | null }): Promise<boolean>
  qsy(spot: SpotRow, target: { freqHz: number; mode: string | null }): Promise<"sent" | "program" | "copied">
  /** Put a station into a decoder program. It sends nothing by itself. */
  fillDecoder(program: string, call: string, grid: string): Promise<void>
  /**
   * A function key. `sent`: the station relays it to the app that sends for
   * the station owner, which decides whether it goes on the air. The logger
   * keys nothing.
   */
  /** Other programs' logs, and the backup of new contacts. */
  logFiles(): Promise<FilesView>
  changeLogFile(file: LogFile, act: LogFileAct): Promise<FilesView>
  /** Pick a log file to add. Null when they cancel. */
  /** Fetch the whole logbook a service keeps, as a copy beside the log. */
  fetchLogbook(service: LogbookService): Promise<FilesView>
  chooseLogFile(): Promise<FilesView | null>
  /** Read the files due now. Null when none was. */
  readLogFiles(moment: "start" | "connect" | "change"): Promise<FilesView | null>
  radioHolder(): Promise<RadioHolderView>
  setRadioHolder(settings: RadioHolderSettings): Promise<RadioHolderView>
  contestLog(): Promise<ContestLogView>
  setContestLog(settings: ContestLogSettings): Promise<ContestLogView>
  programs(): Promise<ProgramView[]>
  setPrograms(programs: OtherProgram[]): Promise<ProgramView[]>
  /** Send the newest contact to a program again. */
  tellAgain(address: string): Promise<string>
  setBackup(on: boolean, folder: string | null): Promise<FilesView>
  /** Pick the folder for the backup. Null when they cancel. */
  chooseBackup(): Promise<FilesView | null>
  restoreBackup(): Promise<FilesView>
  /** Write a recovery folder into `folder` and read it back. */
  makeRecovery(wish: { folder: string; programs: string | null; countries: string | null }): Promise<Recovery>
  checkRecovery(folder: string): Promise<Recovery>
  /** Add what this computer lacks. `countries` also takes the country file. */
  takeRecovery(folder: string, countries: boolean): Promise<Taken>
  /** Why the last new contact is not in the backup, or null. */
  backupProblem(): Promise<string | null>
  /** Ask the station to point its antenna. Rejects when no station would hear it. */
  pointAntenna(target: string, azimuth: number, longPath: boolean): Promise<void>
  /** Keep the window above the others. */
  setOnTop(on: boolean): Promise<void>
  voiceView(): Promise<VoiceView>
  voiceDevices(): Promise<{ inputs: string[]; outputs: string[] }>
  /** Play an alert on this output: one channel of 16 bit samples at 48 kHz, as base64. */
  playSound(output: string, data: string): Promise<void>
  /** While on, no sound of this window is played on such an output. */
  quietSounds(on: boolean): Promise<void>
  setVoice(settings: VoiceEdit): Promise<VoiceView>
  /** Record everything the radio gives, for a whole contest, until it is switched off. */
  setVoiceTape(on: boolean): Promise<VoiceView>
  setVoiceProfile(operator: string, profile: VoiceProfile): Promise<VoiceView>
  /** Pick the program that writes speech down, or its model. */
  chooseVoiceReader(model: boolean): Promise<VoiceView>
  forgetVoiceReader(): Promise<VoiceView>
  /** On the operator's speaker, never on the radio's sound card. */
  voicePlay(play: Play): Promise<void>
  /** Which radio is typed for and which one sends, 0 or 1. The ears follow. */
  voiceAttend(typed: number, sends: number | null): Promise<void>
  /** Stop playing and recording. */
  voiceStop(): Promise<void>
  /** Open the operator's microphone for a check or a message. */
  voiceRecord(operator: string): Promise<void>
  voiceMessages(operator: string): Promise<VoiceMessage[]>
  /** Save the last take as a message, or delete one. */
  voiceMessage(operator: string, name: string, save: boolean): Promise<VoiceMessage[]>
  /** Newest first. */
  voiceClips(): Promise<Clip[]>
  /** Keep the last `seconds` of what the radio gave. */
  keepClip(seconds: number, about: { freqHz: number | null; mode: string; call: string; contact: number | null }): Promise<Clip>
  /** Null deletes it. */
  changeClip(id: string, keep: boolean | null): Promise<Clip[]>
  /** Have the operator's program write it down. */
  readOutClip(id: string): Promise<string>
  /** `radio` names one that the logger does not use, or is empty for its own. */
  sendMessage(kind: MessageKind, text: string, label: string, wpm: number | null, radio?: string): Promise<MessageSent>
  /** Arm voice keying, keep it armed, or switch it off. The program that sends the voice keys the radio, never the logger. */
  armVox(on: boolean, renew: boolean, operator: string, byHand?: boolean, talk?: boolean): Promise<void>
  /** Esc: stop one message, or with null every message the logger asked for, on every radio. True when the stop reached the station. */
  /** Give a CW message that waits or is on the air another text. The app that sends decides, and says what goes out. */
  changeMessage(requestId: string, text: string, radio: string): Promise<boolean>
  stopMessages(requestId: string | null): Promise<boolean>
  /** Tell the other apps which contest this is, or none with an empty id. It keys and tunes nothing. */
  /** The stations to mark on the waterfalls of the other apps. */
  setMarkers(markers: BandMarker[]): Promise<void>
  /** Say to the other apps which station the operator picked. */
  stationPicked(call: string, grid: string, freqHz: number | null): Promise<void>
  /** What the apps of the suite recorded on this computer. */
  recordings(): Promise<RecordingEntry[]>
  /** Take one off that list. The file stays. */
  forgetRecording(id: string): Promise<void>
  /** Show one in the file manager. */
  showRecording(id: string): Promise<void>
  tellContest(contest: string, exchange: string, unassisted: boolean): Promise<void>
}

type TauriWindow = { __TAURI_INTERNALS__?: unknown }

export async function connect(): Promise<Backend> {
  if ((window as TauriWindow).__TAURI_INTERNALS__) return tauriBackend()
  const { previewBackend } = await import("./preview.ts")
  return previewBackend()
}

/** What the usual window hands over when this one is a practice, or null. */
export async function practiceSeed(): Promise<PracticeSeed | null> {
  if ((window as TauriWindow).__TAURI_INTERNALS__) {
    const { invoke } = await import("@tauri-apps/api/core")
    return invoke("practice_seed")
  }
  const { previewPractice } = await import("./preview.ts")
  return previewPractice()
}

async function tauriBackend(): Promise<Backend> {
  const { invoke } = await import("@tauri-apps/api/core")
  const { listen } = await import("@tauri-apps/api/event")
  const dialog = await import("@tauri-apps/plugin-dialog")
  const adif = [{ name: "ADIF", extensions: ["adi", "adif"] }]
  return {
    preview: false,
    windowPicture: async () => new Blob([await invoke<ArrayBuffer>("window_picture")], { type: "image/png" }),
    saveWindowPicture: (name) => invoke("window_picture_save", { name }),
    info: () => invoke("logbook_info"),
    saveProfile: (edit) => invoke("save_profile", { edit }),
    logTotals: () => invoke("log_totals"),
    operators: () => invoke("operators"),
    positions: () => invoke("positions"),
    shifts: () => invoke("shifts"),
    sit: (seat) => invoke("sit", { seat }),
    awards: (sources) => invoke("awards", { sources }),
    awardSlots: (award, sources, mode) => invoke("award_slots", { award, sources, mode: mode ? mode.toLowerCase() : null }),
    scorecard: (sources) => invoke("scorecard", { sources }),
    marathon: () => invoke("marathon"),
    check: (line, contest) => invoke("check_entry", { line, contest: contest ?? null }),
    log: (line, confirmDupe, contest) => invoke("log_entry", { line, confirmDupe, contest: contest ?? null }),
    contestScore: (setup) => invoke("contest_score", { setup }),
    contestQtcs: (setup, call) => invoke("contest_qtcs", { setup, call }),
    saveQtc: (setup, entry) => invoke("save_qtc", { setup, entry }),
    deleteQtc: (id) => invoke("delete_qtc", { id }),
    contestSerial: (setup, band) => invoke("contest_serial", { setup, band }),
    contestSpots: (setup, spots) => invoke("contest_spots", { setup, spots }),
    async exportCabrillo(setup, header) {
      const name = `${setup.id.toLowerCase()}.log`
      const path = await dialog.save({ defaultPath: name, filters: [{ name: "Cabrillo", extensions: ["log", "cbr"] }] })
      return path ? invoke("export_cabrillo", { setup, header, path }) : null
    },
    async exportEdi(setup, header) {
      const path = await dialog.save({ defaultPath: `${setup.id.toLowerCase()}.edi`, filters: [{ name: "EDI", extensions: ["edi"] }] })
      return path ? invoke("export_edi", { setup, header, path }) : null
    },
    setScoreboardPassword: (password) => invoke("set_scoreboard_password", { password }),
    postScore: (setup, header, name, user) => invoke("post_score", { setup, header, name, user }),
    search: (query, limit, sort) => invoke("search_log", { query, limit, sort }),
    contact: (id) => invoke("open_contact", { id }),
    editContact: (id, edit) => invoke("edit_contact", { id, edit }),
    deleteContact: (id) => invoke("delete_contact", { id }),
    restoreContact: (id) => invoke("restore_contact", { id }),
    shareLog: (setup) => invoke("share_log", { setup }),
    startPractice: (seed) => invoke("start_practice", { seed }),
    liveStart: (setup) => invoke("live_start", { setup }),
    liveStop: () => invoke("live_stop"),
    liveView: () => invoke("live_view"),
    liveNudge: () => invoke("live_nudge"),
    liveAddresses: () => invoke("live_addresses"),
    liveInvite: (open) => invoke("live_invite", { open }),
    liveDecide: (id, accept) => invoke("live_decide", { id, accept }),
    liveRemove: (id) => invoke("live_remove", { id }),
    livePass: (to, spot) => invoke("live_pass", { to, spot }),
    livePutAway: (id) => invoke("live_put_away", { id }),
    liveLook: (address) => invoke("live_look", { address }),
    liveJoin: (join) => invoke("live_join", { join }),
    liveLeave: (direct) => invoke("live_leave", { direct }),
    pageLog: () => invoke("page_log"),
    pageLogAllow: (may) => invoke("page_log_allow", { may }),
    screensStart: (address) => invoke("screens_start", { address }),
    radiosLook: () => invoke("radios_look"),
    stationIdentity: () => invoke("station_identity"),
    radiosChoose: (name) => invoke("radios_choose", { name }),
    screensStop: () => invoke("screens_stop"),
    screensView: () => invoke("screens_view"),
    videoStart: (setup, address, fresh) => invoke("video_start", { setup, address, fresh }),
    videoAddresses: () => invoke("video_addresses"),
    videoLook: (address) => invoke("video_look", { address }),
    videoPlay: (id) => invoke("video_play", { id }),
    videoTvs: () => invoke("video_tvs"),
    videoTvStop: (id) => invoke("video_tv_stop", { id }),
    videoStop: () => invoke("video_stop"),
    videoView: () => invoke("video_view"),
    videoShow: (picture) => invoke("video_show", { picture }),
    screensAddresses: () => invoke("screens_addresses"),
    screensShow: (map, spots) => invoke("screens_show", { map, spots }),
    screensInvite: (open) => invoke("screens_invite", { open }),
    screensDecide: (id, accept) => invoke("screens_decide", { id, accept }),
    screensChoose: (id, show) => invoke("screens_choose", { id, show }),
    screensRemove: (id) => invoke("screens_remove", { id }),
    async newActivationKey() {
      const path = await dialog.save({ defaultPath: "activation.key" })
      if (path) await invoke("new_activation_key", { path })
      return path
    },
    async pickFolder() {
      const path = await dialog.open({ multiple: false, directory: true })
      return typeof path === "string" ? path : null
    },
    sharedContacts: (keyFile) => invoke("shared_contacts", { keyFile }),
    resolveConflict: (keyFile, contact, version) => invoke("resolve_conflict", { keyFile, contact, version }),
    deletedContacts: () => invoke("deleted_contacts"),
    autoSend: () => invoke("auto_send"),
    setAutoSend: (target, on) => invoke("set_auto_send", { target, on }),
    unsent: (target) => invoke("unsent", { target }),
    async exportUnsent(target) {
      const path = await dialog.save({ defaultPath: `waiting-${target}.adi`, filters: adif })
      return path ? invoke("export_unsent", { target, path }) : null
    },
    markSent: (target, ids) => invoke("mark_sent", { target, ids }),
    syncStatus: () => invoke("sync_status"),
    setSyncTarget: (target, on) => invoke("set_sync_target", { target, on }),
    queueEarlier: (target) => invoke("queue_earlier", { target }),
    retryFailed: (target) => invoke("retry_failed", { target }),
    lotwSettings: () => invoke("lotw_settings"),
    setLotw: (location, call) => invoke("set_lotw", { location, call }),
    setLotwPlace: (location, call) => invoke("set_lotw_place", { location, call }),
    chooseTqsl: () => invoke("choose_tqsl"),
    sendLotw: () => invoke("send_lotw"),
    serviceAccounts: () => invoke("service_accounts"),
    knownStation: (call) => invoke("known_station", { call }),
    lookUp: (call, again) => invoke("look_up", { call, again }),
    lookupSettings: () => invoke("lookup_settings"),
    setLookup: (settings) => invoke("set_lookup", { settings }),
    setLookupAccount: (source, user, secret) => invoke("set_lookup_account", { source, user, secret }),
    checkLookup: (source) => invoke("check_lookup", { source }),
    clearLookups: () => invoke("clear_lookups"),
    setAccount: (target, call, nickname, secret) => invoke("set_account", { target, call, nickname, secret }),
    forgetAccount: (target) => invoke("forget_account", { target }),
    setOtherAccount: (target, call, secret) => invoke("set_other_account", { target, call, secret }),
    checkAccount: (target) => invoke("check_account", { target }),
    sendService: (target) => invoke("send_service", { target }),
    callAids: (typed) => invoke("call_aids", { typed }),
    loadCallFiles: (checkPartial, callHistory) => invoke("load_call_files", { checkPartial, callHistory }),
    loadCountryFile: (file) => invoke("load_country_file", { file }),
    builtinContests: () => invoke("builtin_contests"),
    async loadContestDefinition() {
      const file = await dialog.open({ multiple: false, directory: false, filters: [{ name: "Contest definition", extensions: ["json"] }] })
      return typeof file === "string" ? invoke("load_contest_definition", { file }) : null
    },
    async pickFile(kind) {
      const filters =
        kind === "checkPartial"
          ? [{ name: "Check partial", extensions: ["scp", "SCP", "txt"] }]
          : kind === "callHistory"
            ? [{ name: "Call history", extensions: ["txt", "csv"] }]
            : kind === "countries"
              ? [{ name: "Country file", extensions: ["csv", "dat"] }]
              : // A key may have any name.
                []
      const path = await dialog.open({ multiple: false, directory: false, filters })
      return typeof path === "string" ? path : null
    },
    qslQueue: (route, perCard) => invoke("qsl_queue", { route, perCard }),
    contactsWith: (call, from, to) => invoke("contacts_with", { call, from, to }),
    markQsl: (ids, action) => invoke("mark_qsl", { ids, action }),
    fillContacts: (ids, place, grid) => invoke("fill_contacts", { ids, place, grid }),
    correctContacts: (ids, fix) => invoke("correct_contacts", { ids, fix }),
    findDuplicates: (minutes) => invoke("find_duplicates", { minutes }),
    fetchConfirmations: (source, all) => invoke("fetch_confirmations", { source, all }),
    async readConfirmations(source) {
      const path = await dialog.open({ multiple: false, directory: false, filters: adif })
      return typeof path === "string" ? invoke("read_confirmations", { path, source }) : null
    },
    async importAdif(started) {
      const path = await dialog.open({ multiple: false, directory: false, filters: adif })
      if (typeof path !== "string") return null
      started()
      return invoke("import_adif", { path })
    },
    async importCabrillo(digital, started) {
      const path = await dialog.open({ multiple: false, directory: false, filters: [{ name: "Cabrillo", extensions: ["log", "cbr", "txt"] }] })
      if (typeof path !== "string") return null
      started()
      return invoke("import_cabrillo", { path, digital })
    },
    async exportAdif() {
      const path = await dialog.save({ defaultPath: "fathomlogger.adi", filters: adif })
      return path ? invoke("export_adif", { path }) : null
    },
    summitChases: (from, to) => invoke("summit_chases", { from, to }),
    nearPlaces: (grid, km) => invoke("near_places", { grid, km }),
    bestBands: (to, season) => invoke("best_bands", { to, season }),
    chanceMap: (season) => invoke("chance_map", { season }),
    useAntenna: (name) => invoke("use_antenna", { name }),
    antennaInUse: () => invoke("antenna_in_use"),
    compareAntennas: (first, second) => invoke("compare_antennas", { first, second }),
    forgetAntennas: () => invoke("forget_antennas"),
    outings: () => invoke("outings"),
    async exportOutings(chosen) {
      const folder = await dialog.open({ multiple: false, directory: true })
      return typeof folder === "string" ? invoke("export_outings", { chosen, folder }) : null
    },
    async exportChases(lines) {
      const path = await dialog.save({ defaultPath: "sota-chaser.csv", filters: [{ name: "CSV", extensions: ["csv"] }] })
      return path ? invoke("export_chases", { lines, path }) : null
    },
    async exportFinal(keyFile) {
      const path = await dialog.save({ defaultPath: "final-log.adi", filters: adif })
      return path ? invoke("export_final", { keyFile, path }) : null
    },
    busView: () => invoke("bus_view"),
    onBus: (handler) => listen<BusView>("bus", (e) => handler(e.payload)),
    onDecodes: (handler) => listen<Decode[]>("decodes", (e) => handler(e.payload)),
    recentDecodes: () => invoke("recent_decodes"),
    isOffline: () => invoke("is_offline"),
    facts: () => invoke("facts"),
    showLogFile: () => invoke("show_log_file"),
    diagnosis: () => invoke("log_look"),
    noteDiagnosis: (text) => invoke("log_note", { text }),
    showDataFolder: () => invoke("show_data_folder"),
    async saveReport(text) {
      const path = await dialog.save({ defaultPath: "fathomlogger-report.txt", filters: [{ name: "Text", extensions: ["txt"] }] })
      return path ? invoke("save_report", { text, path }) : null
    },
    setOffline: (off) => invoke("set_offline", { off }),
    updates: {
      look: () => invoke("updates_look"),
      check: () => invoke("updates_check"),
      set: (on, test) => invoke("updates_set", { on, test }),
      skip: (version) => invoke("updates_skip", { version }),
      get: (version) => invoke("updates_get", { version }),
      install: (version) => invoke("updates_install", { version }),
      open: (page) => invoke("updates_open", { page }),
    },
    onUpdates: (show) => listen<UpdateView>("updates", (e) => show(e.payload)),
    onOffline: (handler) => listen<boolean>("offline", (e) => handler(e.payload)),
    onLogged: (handler) => listen<string>("logged", (e) => handler(e.payload)),
    connectCluster: (endpoint, login, kind) => invoke("connect_cluster", { endpoint, login, kind }),
    disconnectCluster: (session) => invoke("disconnect_cluster", { session }),
    postToCluster: (session) => invoke("post_to_cluster", { session }),
    postSpot: (session, call, freqHz, note) => invoke("post_spot", { session, call, freqHz, note }),
    clearSpots: () => invoke("clear_spots"),
    dropDraft: (id) => invoke("drop_draft", { id }),
    setCounted: (counted) => invoke("set_counted", { counted }),
    scriptStatus: () => invoke("script_status"),
    chooseScript: () => invoke("choose_script"),
    forgetScript: () => invoke("forget_script"),
    setScript: (on, feeds) => invoke("set_script", { on, feeds }),
    runScript: (roster, test) => invoke("run_script", { roster, test }),
    setHunt: (hunt, own, sources) => invoke("set_hunt", { hunt, own, sources }),
    setBusSpots: (on) => invoke("set_bus_spots", { on }),
    setHistory: (on) => invoke("set_history", { on }),
    activity: (query, kind = "") => invoke("activity", { query, kind }),
    heardDay: (fromMs) => invoke("heard_day", { fromMs }),
    fetchReception: (call, side) => invoke("fetch_reception", { call, side }),
    heardAround: (grid) => invoke("heard_around", { grid }),
    spaceWeather: () => invoke("space_weather"),
    aurora: () => invoke("aurora"),
    radar: () => invoke("radar"),
    usable: () => invoke("usable_frequency"),
    streetTile: async (z, x, y) => {
      const bytes = await invoke<ArrayBuffer>("street_tile", { z, x, y })
      return bytes.byteLength ? new Uint8Array(bytes) : null
    },
    streets: () => invoke("streets"),
    keepStreets: (name, bounds) => invoke("keep_streets", { name, bounds }),
    completeStreets: (id) => invoke("complete_streets", { id }),
    stopStreets: () => invoke("stop_streets"),
    forgetStreets: (id) => invoke("forget_streets", { id }),
    sun: (view) => invoke("sun", { view }),
    heardMe: (call) => invoke("heard_me", { call }),
    heardIn: (call) => invoke("heard_in", { call }),
    heardWhere: (call, minutes) => invoke("heard_where", { call, minutes }),
    phones: () => invoke("phones"),
    setParks: (on) => invoke("set_parks", { on }),
    parksFeed: () => invoke("parks_feed"),
    setFlora: (on) => invoke("set_flora", { on }),
    floraFeed: () => invoke("flora_feed"),
    setPhone: (service, on, feeds) => invoke("set_phone", { service, on, feeds }),
    setPhoneAccount: (service, account) => invoke("set_phone_account", { service, account }),
    forgetPhone: (service) => invoke("forget_phone", { service }),
    testPhone: (service) => invoke("test_phone", { service }),
    alertPhones: (text, lines) => invoke("alert_phones", { text, lines }),
    lists: () => invoke("lists"),
    fetchList: (kind) => invoke("fetch_list", { kind }),
    readList: (kind) => invoke("read_list", { kind }),
    forgetList: (kind) => invoke("forget_list", { kind }),
    keepListFresh: (kind, on) => invoke("keep_list_fresh", { kind, on }),
    members: (calls) => invoke("members", { calls }),
    place: (reference) => invoke("place", { reference }),
    askForCard: (call) => invoke("ask_for_card", { call }),
    placeNames: (references) => invoke("place_names", { references }),
    forgetHeard: (query, kind = "") => invoke("forget_heard", { query, kind }),
    qsy: (spot, target) => invoke("qsy", { freqHz: spot.freqHz, mode: spot.mode || null, call: spot.call, target }),
    tuneOther: (radio, spot, target) => invoke("tune_other", { radio, call: spot.call, target }),
    logFiles: () => invoke("log_files"),
    fetchLogbook: (service) => invoke("fetch_logbook", { service }),
    changeLogFile: (file, act) => invoke("change_log_file", { file, act }),
    async chooseLogFile() {
      const path = await dialog.open({ multiple: false, directory: false, filters: adif })
      if (typeof path !== "string") return null
      const file: LogFile = { path, name: "", atStart: true, onConnect: false, onChange: true, toolbar: false, add: false, send: false }
      return invoke("change_log_file", { file, act: "keep" })
    },
    readLogFiles: (moment) => invoke("read_log_files", { moment }),
    fillDecoder: (program, call, grid) => invoke("fill_decoder", { program, call, grid }),
    radioHolder: () => invoke("radio_holder"),
    setRadioHolder: (settings) => invoke("set_radio_holder", { settings }),
    contestLog: () => invoke("contest_log"),
    setContestLog: (settings) => invoke("set_contest_log", { settings }),
    programs: () => invoke("programs"),
    setPrograms: (programs) => invoke("set_programs", { programs }),
    tellAgain: (address) => invoke("tell_again", { address }),
    setBackup: (on, folder) => invoke("set_backup", { on, folder }),
    async chooseBackup() {
      const folder = await dialog.open({ multiple: false, directory: true })
      return typeof folder === "string" ? invoke("set_backup", { on: true, folder }) : null
    },
    restoreBackup: () => invoke("restore_backup"),
    makeRecovery: (wish) => invoke("make_recovery", { wish }),
    checkRecovery: (folder) => invoke("check_recovery", { folder }),
    takeRecovery: (folder, countries) => invoke("take_recovery", { folder, countries }),
    backupProblem: () => invoke("backup_problem"),
    pointAntenna: (target, azimuth, longPath) => invoke("point_antenna", { target, azimuth, longPath }),
    setOnTop: (on) => invoke("set_on_top", { on }),
    voiceView: () => invoke("voice_view"),
    voiceDevices: () => invoke("voice_devices"),
    playSound: (output, data) => invoke("play_sound", { output, data }),
    quietSounds: (on) => invoke("quiet_sounds", { on }),
    setVoice: (settings) => invoke("set_voice", { settings }),
    setVoiceTape: (on) => invoke("set_voice_tape", { on }),
    setVoiceProfile: (operator, profile) => invoke("set_voice_profile", { operator, profile }),
    chooseVoiceReader: (model) => invoke("choose_voice_reader", { model }),
    forgetVoiceReader: () => invoke("forget_voice_reader"),
    voicePlay: (play) => invoke("voice_play", { play }),
    voiceAttend: (typed, sends) => invoke("voice_attend", { typed, sends }),
    voiceStop: () => invoke("voice_stop"),
    voiceRecord: (operator) => invoke("voice_record", { operator }),
    voiceMessages: (operator) => invoke("voice_messages", { operator }),
    voiceMessage: (operator, name, save) => invoke("voice_message", { operator, name, save }),
    voiceClips: () => invoke("voice_clips"),
    keepClip: (seconds, about) => invoke("keep_clip", { seconds, about }),
    changeClip: (id, keep) => invoke("change_clip", { id, keep }),
    readOutClip: (id) => invoke("read_out_clip", { id }),
    sendMessage: (kind, text, label, wpm, radio) => invoke("send_message", { kind, text, label, wpm, radio: radio || null }),
    armVox: (on, renew, operator, byHand = false, talk = false) => invoke("arm_vox", { on, renew, operator, byHand, talk }),
    changeMessage: (requestId, text, radio) => invoke("change_message", { requestId, text, radio: radio || null }),
    stopMessages: (requestId) => invoke("stop_messages", { requestId }),
    setMarkers: (markers) => invoke("set_markers", { markers }),
    stationPicked: (call, grid, freqHz) => invoke("station_picked", { call, grid, freqHz }),
    recordings: () => invoke("recordings"),
    forgetRecording: (id) => invoke("forget_recording", { id }),
    showRecording: (id) => invoke("show_recording", { id }),
    tellContest: (contest, exchange, unassisted) => invoke("tell_contest", { contest, exchange, unassisted }),
  }
}
