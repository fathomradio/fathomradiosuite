// A log in memory for the page opened outside the window, so the entry line
// can be tried and tested in a browser. It stores nothing, and the page says
// "Preview" while it is in use. The rules are a rough copy of the logbook's;
// the logbook in the window is the authority.

import type { PracticeSeed } from "./practice-desk.ts"
import type { UpdateView } from "@fathom/ui"
import { isKind } from "./activity.ts"
import { type Clip, operatorKey, type VoiceMessage, type VoiceView } from "./voice.ts"
import type {
  AutoSend,
  ContestLogView,
  RadioHolderView,
  ListView,
  PhoneView,
  PlannedPark,
  ActivityRow,
  Stay,
  AwardBoard,
  AwardRow,
  TallyRow,
  Backend,
  FilesView,
  LotwView,
  AccountView,

  Check,
  Conflict,
  ContactEdit,
  Corrected,
  QslRoute,
  ContestSetup,
  ContestView,
  HistoryRow,
  LiveSetup,
  LiveView,
  ScreenLine,
  ScreenShow,
  PageLog, ScreensView, VideoShape, VideoTv, VideoView,
  Logged,
  Problem,
  Profile,
  FoundStation,
  LookupSettings,
  ProgramView,
  Row,
  SyncTarget,
  TargetView,
  Seat,
  ShiftRow, HeardWhere, Days, StreetArea } from "./api.ts"
import { parseLocator, path } from "@fathom/map/geo"
import { ratesOf, wholeDefinition } from "./contest.ts"
import { ownRefs } from "./outings.ts"
import fieldDay from "../crates/fathomlogger-core/contests/arrl-field-day.json" with { type: "json" }
import cqWw from "../crates/fathomlogger-core/contests/cq-ww-cw.json" with { type: "json" }
import { queuedNote, SERVICES, SYNC_TARGETS } from "./sync.ts"
import { modeGroup as groupOf, NO_BUS, type BusView, type Decode, type SpotRow } from "./bus.ts"
import { logValue, sortRows } from "./sorting.ts"
import type { EntryFields } from "./entry.ts"
import { NO_SCRIPT, type ScriptView } from "./roster.ts"
import { formatFrequency, parseFrequency } from "./entry.ts"

const BANDS: [string, number, number][] = [
  ["160M", 1_800_000, 2_000_000],
  ["80M", 3_500_000, 4_000_000],
  ["60M", 5_060_000, 5_450_000],
  ["40M", 7_000_000, 7_300_000],
  ["30M", 10_100_000, 10_150_000],
  ["20M", 14_000_000, 14_350_000],
  ["17M", 18_068_000, 18_168_000],
  ["15M", 21_000_000, 21_450_000],
  ["12M", 24_890_000, 24_990_000],
  ["10M", 28_000_000, 29_700_000],
  ["6M", 50_000_000, 54_000_000],
  ["4M", 70_000_000, 71_000_000],
  ["2M", 144_000_000, 148_000_000],
  ["1.25M", 220_000_000, 225_000_000],
  ["70CM", 420_000_000, 450_000_000],
  ["33CM", 902_000_000, 928_000_000],
  ["23CM", 1_240_000_000, 1_300_000_000],
  ["13CM", 2_300_000_000, 2_450_000_000],
  ["9CM", 3_300_000_000, 3_500_000_000],
  ["6CM", 5_650_000_000, 5_925_000_000],
  ["3CM", 10_000_000_000, 10_500_000_000],
  ["1.25CM", 24_000_000_000, 24_250_000_000],
  ["6MM", 47_000_000_000, 47_200_000_000],
  ["4MM", 75_500_000_000, 81_000_000_000],
  ["2.5MM", 119_980_000_000, 123_000_000_000],
  ["2MM", 134_000_000_000, 149_000_000_000],
  ["1MM", 241_000_000_000, 250_000_000_000],
]

const CALL = /^([A-Z0-9]{1,4}\/)?[A-Z0-9]{1,3}[0-9][A-Z0-9]{0,3}[A-Z](\/[A-Z0-9]{1,4})?$/
const DUPE_MINUTES = 30

function band(hz: number | null): string | null {
  if (hz === null) return null
  return BANDS.find(([, lo, hi]) => hz >= lo && hz <= hi)?.[0] ?? null
}

/** The award mode group, as the logbook groups modes. */
function modeGroup(r: Row): string {
  return groupOf(r.mode) || "Digital"
}

/**
 * The preview's pretend station: FathomCW is on the bus and no radio is open,
 * so a QSY copies the frequency. Spots are fictional calls.
 */
function previewSpots(at: number): SpotRow[] {
  const spot = (call: string, freqHz: number, band: string, mode: string, ago: number, comment: string): SpotRow => ({
    call,
    freqHz,
    mhz: formatFrequency(freqHz),
    band,
    mode,
    sources: ["suite"],
    reporter: "fathomcw",
    comment,
    heardMs: at - ago * 1000,
    dupe: false,
    entity: "United States",
    needs: [],
    activations: [],
  })
  const decoded = (call: string, audioHz: number, snr: number, message: string, to: string, ago: number, grid = to ? "" : "FN32"): SpotRow => {
    const freqHz = 14_074_000 + audioHz
    return { ...spot(call, freqHz, "20M", "FT8", ago, message), reporter: "wsjtx", ...(grid && { grid }), decode: { id: call, utcMs: at - ago * 1000, program: "WSJT-X", message, mode: "FT8", freqHz, band: "20M", audioHz, snr, dtMs: 200, call, to, grid, powerDbm: null, doubtful: false, playback: false } }
  }
  return [
    { ...spot("K1ABC", 14_025_000, "20M", "CW", 20, "CQ POTA US-9998"), needs: ["new park"], activations: [{ program: "POTA", reference: "US-9998", name: "Example Ridge", status: "new" }] },
    { ...spot("W1AMXY", 7_030_500, "40M", "CW", 75, "CQ"), sources: ["suite", "cluster", "rbn"], ages: { suite: at - 75_000, cluster: at - 400_000, rbn: at - 90_000 }, trust: "sure", reporters: 4, movedFrom: "7.0195", grid: "FN31", homeState: "CT", counties: ["CT,Hartford"], needs: ["new grid", "new county, at home"] },
    { ...spot("K1AMXT", 14_060_000, "20M", "CW", 140, "CQ EU QRP"), trust: "doubtful", reporters: 1, maybe: "K1AMXR", homeState: "MA", counties: ["MA,Hampden", "MA,Hampshire"], needs: ["new county, perhaps"] },
    decoded("K1ABD", 1_200, -11, "N0CALL K1ABD -07", "N0CALL", 12),
    decoded("K1AMXY", 640, -4, "W1AMXT K1AMXY IO83", "W1AMXT", 12, "IO83"),
    decoded("W1AMXT", 2_310, -19, "CQ W1AMXT FN32", "", 12),
  ]
}

/** Two pretend conflicts for the Shared log dialog: one edited on both sides, one edited and deleted. */
function previewConflicts(): Conflict[] {
  const row = (id: number, call: string, time: string): Row => ({
    id,
    date: "2026-12-17",
    time,
    call,
    band: "20M",
    mode: "CW",
    mhz: "14.025",
    rstSent: "599",
    rstRcvd: "579",
    exchangeSent: "",
    exchangeRcvd: "",
    theirRef: "",
    myRef: "US-9998",
    comment: "",
  })
  const side = (r: Row, version: string, shown: boolean, deleted = false) => ({ version, shown, deleted, row: r, station: "N0CALL" })
  const [a, b] = [row(1, "K1ABC", "1944"), row(2, "W1AMXY", "1951")]
  return [
    {
      contact: "01",
      sides: [side(a, "a1", true), side(a, "a2", false)],
      differences: [
        { name: "RST_RCVD", values: ["579", "559"] },
        { name: "COMMENT", values: ["QRP, ridge trail", null] },
      ],
    },
    { contact: "02", sides: [side(b, "b1", true), side(b, "b2", false, true)], differences: [{ name: "NAME", values: ["Ann", null] }] },
  ]
}

export function previewBackend(now: () => Date = () => new Date()): Backend {
  let script: ScriptView = NO_SCRIPT
  type Stored = Row & { station: string; operator: string; at: number; contest: string | null; name: string; grid: string; state: string; mhzRx?: string; propagation?: string; myGrid?: string; power?: string; myAntenna?: string; myRig?: string } & Partial<Pick<ContactEdit, "timeOff" | "qth" | "county" | "cqZone" | "ituZone" | "iota" | "stationCall" | "operator" | "myName" | "myCity" | "myState" | "myCounty" | "myCqZone" | "myItuZone" | "myIota" | "leftOut">>
  const rows: Stored[] = []
  /** Deleted contacts, most recently deleted first. */
  const deleted: Stored[] = []
  const conflicts = previewConflicts()
  const history = new Map<number, HistoryRow[]>()
  /** Card state per contact: QSL_SENT, its route, and whether a card came. */
  const qsl = new Map<number, { sent: "Q" | "N" | "Y"; route: QslRoute; rcvd: boolean }>()
  const record = (id: number, kind: HistoryRow["kind"], changes: string[] = []) => {
    const list = history.get(id) ?? []
    const iso = now().toISOString()
    list.push({ revision: list.length + 2, kind, at: `${iso.slice(0, 10)} ${iso.slice(11, 13)}${iso.slice(14, 16)}`, changes })
    history.set(id, list)
  }
  const editOf = (r: Stored): ContactEdit => ({
    call: r.call,
    date: r.date,
    time: r.time,
    mhz: r.mhz,
    band: r.band,
    mode: r.mode,
    rstSent: r.rstSent,
    rstRcvd: r.rstRcvd,
    exchangeSent: r.exchangeSent,
    exchangeRcvd: r.exchangeRcvd,
    name: r.name,
    grid: r.grid,
    state: r.state,
    comment: r.comment,
    theirRef: r.theirRef,
    myRef: r.myRef,
    satellite: r.satellite ?? "",
    mhzRx: r.mhzRx ?? "",
    propagation: r.propagation ?? "",
    myGrid: r.myGrid ?? "",
    power: r.power ?? "",
    myAntenna: r.myAntenna ?? "",
    myRig: r.myRig ?? "",
    timeOff: r.timeOff ?? "",
    qth: r.qth ?? "",
    county: r.county ?? "",
    cqZone: r.cqZone ?? "",
    ituZone: r.ituZone ?? "",
    iota: r.iota ?? "",
    stationCall: r.stationCall ?? "",
    operator: r.operator ?? "",
    myName: r.myName ?? "",
    myCity: r.myCity ?? "",
    myState: r.myState ?? "",
    myCounty: r.myCounty ?? "",
    myCqZone: r.myCqZone ?? "",
    myItuZone: r.myItuZone ?? "",
    myIota: r.myIota ?? "",
    leftOut: r.leftOut ?? false,
  })
  const stored = (id: number) => {
    const r = rows.find((x) => x.id === id)
    if (!r) throw new Error("that contact is not in the log")
    return r
  }
  const plain = ({ station: _station, operator: _operator, at: _at, contest: _c, name: _n, grid, state: _s, ...row }: Stored): Row => ({
    ...row, grid: grid || null, confirmations: qsl.get(row.id)?.rcvd ? ["card"] : [],
  })
  let profile: Profile | null = null
  let streetAreas: StreetArea[] = [{ id: 1, name: "Example Park", have: 388, of: 412, bytes: 19_800_000 }]
  let seat: Seat = { position: null, helper: null }
  const shifts: ShiftRow[] = []
  const startShift = (operator: string, to: Seat) => {
    const startMs = now().getTime()
    if (shifts[0]) shifts[0] = { ...shifts[0], endMs: startMs }
    shifts.unshift({ operator, ...to, startMs, endMs: null })
    seat = to
  }
  let next = 1
  // The preview's upload queue: which contacts wait for each switched-on target.
  const syncOn = new Set<SyncTarget>()
  const waiting = new Map<SyncTarget, Set<number>>(SYNC_TARGETS.map(([t]) => [t, new Set<number>()]))
  const sent = new Map<SyncTarget, number>()
  let auto: AutoSend[] = []
  let programs: ProgramView[] = []
  let phones: PhoneView[] = (["pushover", "ntfy"] as const).map((service) => ({ service, on: false, cluster: true, suite: true, parks: true, saved: false, sent: 0, waiting: 0, problem: "" }))
  let lists: ListView[] = (["lotw", "eqsl", "clublog", "parks", "summits", "us", "canada", "zips", "hunted"] as const).map((kind) => ({ kind, rows: 0, fetchedMs: 0, fresh: false, busy: false, problem: "" }))
  const quiet = { peakDb: -120, meanDb: -120, clipped: 0 }
  let voice: VoiceView = {
    on: false, radio: "", second: "", ears: "own", speaker: "", monitor: false, minutes: 5, withContacts: false, keepDays: 30, reader: null, model: null, profiles: {},
    listening: false, level: quiet, past: 0, playing: null, recording: null, micLevel: quiet, take: null, clips: 0, folder: "~/fathomlogger/log.voice", messages: "~/fathomlogger/log.voice/messages", problem: "", tapeSince: null, tape: { running: false, seconds: 0, breaks: 0, folder: "~/fathomlogger/log.voice/contest" },
  }
  let clips: Clip[] = []
  const voiceMessages: Record<string, VoiceMessage[]> = {}
  let radioHolder: RadioHolderView = { on: false, kind: "n3fjp", address: "127.0.0.1:1100", tune: false, fill: false, contacts: false, connected: false, program: "", freqHz: 0, stored: 0, problem: "" }
  let contestLog: ContestLogView = { on: false, port: 12060, radio: true, heardMs: 0, station: "", contacts: 0, problem: "" }
  const queueRow = (r: Stored, targets: Iterable<SyncTarget>) => {
    for (const t of targets) waiting.get(t)!.add(r.id)
  }
  const syncStatus = async (): Promise<TargetView[]> =>
    SYNC_TARGETS.map(([target, name, what]) => ({
      target,
      name,
      takes: what,
      on: syncOn.has(target),
      waiting: waiting.get(target)!.size,
      sent: sent.get(target) ?? 0,
      failed: 0,
      conflicts: 0,
      lastError: null,
    }))
  /** The preview's own small reading of the logbook's search language. */
  const finds = (query: string, r: Pick<Row, "call" | "band" | "mode" | "date" | "time" | "comment"> & Partial<Pick<Stored, "station" | "operator" | "theirRef" | "myRef" | "grid" | "satellite">>) => {
    const filters = new Map<string, string>()
    const words: string[] = []
    for (const term of query.toUpperCase().split(/\s+/)) {
      const match = /^(CALL|STATION|OPERATOR|DATE|UTC|BAND|MODE|GRID|PARK|MYPARK|SUMMIT|MYSUMMIT|CONFIRMED|DXCC|STATE|COUNTY|SAT|CQZ|ITUZ|CONT|PROVINCE|PREFIX|IOTA):(.*)$/.exec(term)
      if (!match) {
        words.push(...term.split(/[^A-Z0-9/-]/).filter(Boolean))
        continue
      }
      const [, key, value] = match
      if (!value || filters.has(key)) return false
      filters.set(key, key === "DATE" ? (value === "TODAY" ? now().toISOString().slice(0, 10) : value).replaceAll("-", "") : key === "UTC" ? value.replaceAll(":", "") : value)
    }
    const fields: Record<string, string> = {
      CALL: r.call, BAND: r.band, MODE: r.mode, STATION: r.station ?? "", OPERATOR: r.operator ?? "",
      DATE: r.date.replaceAll("-", ""), UTC: r.time,
    }
    const family = r.mode === "CW" ? "CW" : /^(SSB|USB|LSB|FM|AM|DIGITALVOICE)$/.test(r.mode) ? "PHONE" : "DIGITAL"
    const like = (pattern: string, text: string) =>
      new RegExp(`^${pattern.split("*").map((part) => part.replace(/[^A-Z0-9/]/g, "\\$&")).join(".*")}$`).test(text)
    const passes = (key: string, value: string) => {
      switch (key) {
        case "CALL": return like(value, r.call.toUpperCase())
        case "MODE": return value === "PHONE" || value === "DIGITAL" ? family === value : r.mode.toUpperCase() === value
        case "DATE": return /^(\d{4}|\d{6}|\d{8})$/.test(value) && fields.DATE.startsWith(value)
        case "SAT": return value === "YES" ? !!r.satellite : value === "NO" ? !r.satellite : r.satellite === value.replaceAll("_", " ")
        case "GRID": return !!r.grid?.toUpperCase().startsWith(value)
        case "PARK": case "SUMMIT": return r.theirRef?.toUpperCase() === value
        case "MYPARK": case "MYSUMMIT": return r.myRef?.toUpperCase() === value
        // The preview's contacts have no card, entity, state or county.
        case "CONFIRMED": return value === "NO" && r.station !== undefined
        default: return fields[key]?.toUpperCase() === value
      }
    }
    for (const [key, value] of filters) if (!passes(key, value)) return false
    const tokens = [r.call, r.theirRef, r.myRef, r.grid, r.comment].join(" ").toUpperCase().split(/[^A-Z0-9/-]/)
    return words.every((word) => tokens.some((token) => token.startsWith(word)))
  }
  let heard: ActivityRow[] = []
  const hear = () => {
    if (!bus.historyOn) return
    heard = bus.spots.map((s) => ({
      contact: null, happened: null, at: new Date(s.heardMs).toISOString().slice(0, 16).replace("T", " ").replace(/:(?=\d\d$)/, ""), since: null,
      call: s.call, mhz: s.mhz, band: s.band ?? "", mode: s.mode, heardBy: `${s.reporter} · ${s.sources.join(" ")}`, comment: s.comment,
    }))
    // As if FathomDigital had received a file.
    heard.push({
      contact: null, happened: "transfer", at: heard[0]?.at ?? "2026-12-17 1944", since: null,
      call: "K1ABD", mhz: "", band: "", mode: "", heardBy: "fathomdigital", comment: "net.txt from K1ABD, 40 bytes: whole and checked",
    })
    const own = (happened: string, call: string, since: string | null, comment: string): ActivityRow => ({
      contact: null, happened, at: "2026-12-17 1952", since, call, mhz: happened === "equipment" ? "" : "14.0750", band: happened === "equipment" ? "" : "20M", mode: happened === "equipment" ? "" : "FT8", heardBy: happened === "message" ? "decoder" : "fathomlogger", comment,
    })
    heard.push(own("message", "K1ABD", null, "Heard: N0CALL K1ABD -09"), own("frequency", "", "2026-12-17 1931", "The radio stayed here"), own("equipment", "", null, "The radio stopped answering"))
  }
  const heardFor = (query: string) => heard.filter((r) => finds(query, { ...r, date: r.at.slice(0, 10), time: r.at.slice(11) }))
  let antenna: string | null = null
  let antennas: [string, number][] = [["Beam", 212], ["Wire", 187]]
  let bus: BusView = { ...NO_BUS, connected: true, peers: ["fathomcw"], messages: true, gpsGrid: "FN31pr" }
  const decodeListeners = new Set<(rows: Decode[]) => void>()
  const busListeners = new Set<(view: BusView) => void>()
  const showBus = () => {
    const spots = bus.spotsOn
      ? bus.spots.map((s) => ({ ...s, dupe: !!dupeOf({ call: s.call, freqHz: s.freqHz, mode: s.mode }) }))
      : []
    bus = { ...bus, spots }
    busListeners.forEach((listen) => listen(bus))
  }

  function problems(line: EntryFields): Problem[] {
    const out: Problem[] = []
    const call = line.call.trim()
    if (!call) out.push({ field: "call", message: "type a call" })
    else if (!CALL.test(call)) out.push({ field: "call", message: `${call} is not a callsign` })
    if (line.freqHz === null && line.band) return out
    if (line.freqHz === null) out.push({ field: "freqHz", message: "no frequency" })
    else if (!band(line.freqHz)) out.push({ field: "freqHz", message: `${line.freqHz} Hz is outside the amateur bands` })
    if (!line.mode.trim()) out.push({ field: "mode", message: "no mode" })
    if (line.satellite !== undefined && !line.satellite.trim()) out.push({ field: "satellite", message: "name the satellite" })
    return out
  }

  function dupeOf(line: Pick<EntryFields, "call" | "freqHz" | "mode" | "satellite">): Row | null {
    const b = band(line.freqHz)
    const t = now().getTime()
    return (
      rows.find(
        (r) =>
          r.call === line.call.trim() &&
          r.band === b &&
          r.mode === line.mode.trim().toUpperCase() &&
          (r.satellite ?? "") === (line.satellite?.trim().toUpperCase() ?? "") &&
          t - r.at < DUPE_MINUTES * 60_000,
      ) ?? null
    )
  }

  /** The session's contacts, oldest first. */
  const session = (c: ContestSetup) =>
    rows
      .filter((r) => r.contest === c.id && (!c.since || r.date >= c.since.replace(/^(\d{4})-?(\d{2})-?(\d{2})$/, "$1-$2-$3")))
      .reverse()

  // The preview knows no entities, so a DXCC multiplier never counts here.
  const multiplierOf = (c: ContestSetup, exchange: string): string | null => {
    const x = exchange.trim().toUpperCase()
    if (c.multiplier === "state") return /^[A-Z]{2}$/.test(x) ? x : null
    if (c.multiplier === "grid") return /^[A-R]{2}[0-9]{2}([A-X]{2})?$/.test(x) ? x.slice(0, 4) : null
    return null
  }

  const sameSlot = (r: Row, line: Pick<EntryFields, "call" | "freqHz" | "mode">) =>
    r.call === line.call.trim() && r.band === band(line.freqHz) && r.mode === line.mode.trim().toUpperCase()

  const check = async (line: EntryFields, contest?: ContestSetup | null): Promise<Check> => {
    const p = problems(line)
    if (!contest || p.length) {
      const dupe = p.length ? null : dupeOf(line)
      return { band: band(line.freqHz) ?? line.band ?? null, dupe, problems: p, ready: !p.length && !dupe, contest: null }
    }
    const earlier = session(contest)
    const dupe = earlier.find((r) => sameSlot(r, line)) ?? null
    const mult = multiplierOf(contest, line.exchangeRcvd)
    const newMultiplier = !dupe && mult !== null && !earlier.some((r) => multiplierOf(contest, r.exchangeRcvd) === mult)
    return {
      band: band(line.freqHz) ?? line.band ?? null,
      dupe,
      problems: p,
      ready: !dupe,
      contest: { points: dupe ? 0 : contest.points, newMultiplier },
    }
  }

  const contestScore = async (c: ContestSetup): Promise<ContestView> => {
    const seen = new Set<string>()
    const mults = new Set<string>()
    let dupes = 0
    for (const r of session(c)) {
      const key = `${r.call}|${r.band}|${r.mode}`
      if (seen.has(key)) {
        dupes++
        continue
      }
      seen.add(key)
      const m = multiplierOf(c, r.exchangeRcvd)
      if (m) mults.add(m)
    }
    const points = seen.size * c.points
    const total = c.multiplier === "none" ? points : points * mults.size
    const rates = ratesOf(session(c), now(), c.offMinutes ?? null)
    const bands = new Map<string, Set<string>>()
    const multsOn = new Map<string, number>()
    const met = new Set<string>()
    for (const r of session(c)) {
      const m = multiplierOf(c, r.exchangeRcvd)
      const fresh = m && !met.has(m) ? 1 : 0
      if (m) met.add(m)
      const at = r.band ?? ""
      const known = bands.get(at) ?? new Set<string>()
      bands.set(at, known.add(`${r.call}|${r.mode}`))
      multsOn.set(at, (multsOn.get(at) ?? 0) + fresh)
    }
    const byBand = [...bands].map(([b, calls]) => ({ band: b, qsos: calls.size, points: calls.size * c.points, multipliers: multsOn.get(b) ?? 0 }))
    return { qsos: seen.size, dupes, points, multipliers: mults.size, total, rates, byBand }
  }

  let lookup: LookupSettings = { order: ["qrz", "hamqth", "callook"], on: [], user: "", saved: [], auto: true, fill: false, fillGrid: false, kept: 0, note: "" }
  const looked = new Set<string>()
  const example = (call: string): FoundStation => ({
    call: call.trim().toUpperCase(),
    station: { name: "Avery Example", qth: "Springfield", state: "MA", county: "Hampden", country: "United States", grid: "FN32aa", about: true, iota: "", address: ["Avery Example", "1 Example St", "Springfield MA 00000"], class: "Extra", qslVia: "", lotw: true, eqsl: null, card: null, offset: -300, position: "42.1000, -72.6000" },
    from: { name: "hamqth", qth: "hamqth", state: "hamqth", county: "hamqth", country: "hamqth", address: "hamqth", grid: "callook", class: "callook" },
    home: call.includes("/"),
    askedMs: Date.now(),
    problems: lookup.on.includes("qrz") && !lookup.saved.includes("qrz") ? ["QRZ needs an account. Add it in Settings"] : [],
  })
  let accounts: AccountView[] = (["lotw", ...Object.keys(SERVICES)] as AccountView["target"][]).map((target) => ({ target, call: "", nickname: "", saved: false, fetchedMs: 0, problem: "" }))
  let lotw: LotwView = { location: "", call: "", found: null }
  let files: FilesView = {
    files: [],
    found: ["WSJT-X", "WSJT-X - portable"].map((name) => ({ path: `/home/op/.local/share/${name}/wsjtx_log.adi`, name, atStart: true, onConnect: false, onChange: true, toolbar: false, add: false, send: false })),
    backup: "/home/op/fathomlogger-backup.adi", backupProblem: null, said: "",
  }
  let offline = false
  const noted: string[] = []
  let version: UpdateView = { on: false, test: false, current: "0.1.0", newer: null, older: [], checked_ms: null, problem: null }
  let tellOffline = (_: boolean) => {}
  const backend: Backend = {
    windowPicture: () => Promise.reject(new Error("not in the preview")),
    saveWindowPicture: async () => false,
    preview: true,
    info: async () => ({ path: "preview (not saved)", profile, seat }),
    // The preview's contacts carry no entity, state or zone, so only parks count.
    // The preview has no entities, states or zones.
    awardSlots: async (award) => {
      if (award === "dxcc") {
        const of = (key: string, name: string, cells: (boolean | null)[]) => ({ key, name, worked: cells.some((c) => c !== null), confirmed: cells.includes(true), granted: false, cells })
        return { bands: ["40M", "20M"], complete: false, slots: [of("291", "K United States", [true, false]), of("339", "JA Japan", [null, false]), of("230", "DL Fed. Rep. of Germany", [null, null]), of("54", "UA European Russia", [null, true]), of("5", "OH0 Aland Islands", [null, null])] }
      }
      if (award === "counties") {
        // Every eleventh is worked, and every other one of those confirmed.
        const { counties } = await import("@fathom/map/counties")
        const slots = counties().map(({ code }, n) => {
          const cells = n % 11 ? [null, null] : [n % 2 === 0, null]
          return { key: code, name: code, worked: cells[0] !== null, confirmed: cells[0] === true, granted: false, cells }
        })
        return { bands: ["40M", "20M"], slots, complete: false }
      }
      if (award !== "was") return { bands: [], slots: [], complete: true }
      const cells: Record<string, (boolean | null)[]> = { CT: [true, false], MA: [null, true], TX: [false, null], CA: [null, false], ME: [null, null] }
      const slots = Object.entries(cells).map(([key, cells]) => ({ name: key, key, worked: cells.some((c) => c !== null), confirmed: cells.includes(true), granted: false, cells }))
      return { bands: ["40M", "20M"], slots, complete: false }
    },
    awards: async (): Promise<AwardBoard> => {
      const parks = new Set(rows.flatMap((r) => (r.theirRef ? r.theirRef.split(",") : [])))
      const row = (name: string, total: number | null = null): AwardRow => ({ name, worked: 0, confirmed: 0, granted: null, total })
      const summary = [
        row("DXCC entities"),
        row("US states (WAS)", 50),
        row("CQ zones (WAZ)", 40),
        row("Grids (all bands)"),
        row("Islands (IOTA)"),
        { name: "Parks hunted (POTA)", worked: parks.size, confirmed: null, granted: null, total: null },
        { name: "Parks activated (POTA)", worked: 0, confirmed: null, granted: null, total: null },
      ]
      // Split the same way: only parks count, and only on the band or mode they were worked on.
      const split = (key: (r: Row) => string, order: string[]) => {
        const columns = order.filter((c) => rows.some((r) => key(r) === c))
        return {
          columns,
          rows: summary.map((s) => ({
            name: s.name,
            cells: columns.map((c) => {
              const here = rows.filter((r) => key(r) === c)
              const hunted = here.flatMap((r) => (r.theirRef ? r.theirRef.split(",") : []))
              const worked = s.name === "Parks hunted (POTA)" ? new Set(hunted).size : 0
              return { worked, confirmed: s.confirmed === null ? null : 0, granted: null }
            }),
          })),
        }
      }
      return {
        rows: summary,
        vucc: [],
        byBand: split((r) => r.band, BANDS.map(([b]) => b)),
        byMode: split(modeGroup, ["CW", "Phone", "Digital"]),
        fromCalls: 0,
      }
    },
    logTotals: async () => {
      const today = now().toISOString().slice(0, 10)
      return { contacts: rows.length, today: rows.filter((r) => r.date === today).length, confirmed: rows.filter((r) => r.confirmations?.length).length, entities: 0, last: rows.at(0) ?? null, lastEntity: null }
    },
    operators: async () => {
      const today = now().toISOString().slice(0, 10)
      const totals = new Map<string, { today: number; total: number }>()
      for (const r of rows) {
        if (profile && r.station !== profile.call) continue
        const t = totals.get(r.operator) ?? { today: 0, total: 0 }
        totals.set(r.operator, { today: t.today + Number(r.date === today), total: t.total + 1 })
      }
      return [...totals].map(([call, t]) => ({ call: call || null, ...t })).sort((a, b) => b.today - a.today || b.total - a.total)
    },
    saveProfile: async (edit) => {
      const call = edit.call.trim().toUpperCase()
      if (!call) throw new Error("your callsign cannot be empty")
      const operator = edit.operator.trim().toUpperCase()
      if (operator && !CALL.test(operator)) throw new Error(`${operator} is not a callsign`)
      const power = edit.power.trim() ? Number(edit.power) : null
      if (power !== null && !(power > 0)) throw new Error(`power must be watts above zero, not ${edit.power}`)
      const text = (v: string) => v.trim() || null
      profile = {
        call,
        grid: text(edit.grid.toUpperCase()),
        powerW: power,
        activity:
          edit.place.kind === "parks"
            ? `POTA ${edit.place.refs.toUpperCase()}`
            : edit.place.kind === "summit"
              ? `SOTA ${edit.place.refs.toUpperCase()}`
              : null,
        operator: operator || null,
        antenna: text(edit.antenna),
        rig: text(edit.rig),
      }
      if (!shifts.length || shifts[0].operator !== (operator || call)) startShift(operator || call, { position: seat.position, helper: null })
      return { path: "preview (not saved)", profile, seat }
    },
    positions: async () => {
      const today = now().toISOString().slice(0, 10)
      const at = rows.filter((r) => r.station === profile?.call && r.operator === (profile?.operator ?? ""))
      return seat.position ? [{ call: seat.position, today: at.filter((r) => r.date === today).length, total: at.length }] : []
    },
    shifts: async () => [...shifts],
    sit: async (to) => {
      if (!profile) throw new Error("set your callsign in Settings first")
      const own = profile.operator ?? profile.call
      const helper = to.helper?.trim().toUpperCase() || null
      const position = to.position?.trim().toUpperCase() || null
      if (helper && !CALL.test(helper)) throw new Error(`${helper} is not a callsign`)
      if (position && !/^[A-Z0-9/-]{1,16}$/.test(position)) throw new Error("a position is letters, digits, - and /")
      startShift(own, { position, helper: helper === own ? null : helper })
      return { path: "preview (not saved)", profile, seat }
    },
    check,
    contestScore,
    contestQtcs: async () => ({ left: 10, next: 1, offer: [], noSending: null, noTaking: null, series: [] }),
    saveQtc: async () => { throw new Error("The preview keeps no QTCs") },
    deleteQtc: async () => {},
    async contestSerial() {
      return null
    },
    async contestSpots(_, spots) {
      return spots.map((s) => ({ dupe: rows.some((r) => r.call === s.call), counts: true, needs: s.call === "W1AMXY" ? ["new multiplier"] : [] }))
    },
    exportCabrillo: async () => "Cabrillo export works in the window, not the preview",
    exportEdi: async () => "EDI export works in the window, not the preview",
    setScoreboardPassword: async () => {},
    postScore: async () => ({ ok: true, said: "The preview posts nothing", stop: false }),
    async log(line, confirmDupe, contest): Promise<Logged> {
      const c = await check(line, contest)
      if (c.problems.length) return { kind: "refused", problem: c.problems[0] }
      if (c.dupe && !confirmDupe) return { kind: "dupe", of: c.dupe }
      const at = line.startMs === undefined ? now() : new Date(line.startMs)
      const iso = at.toISOString()
      const row = {
        id: next++,
        at: at.getTime(),
        station: profile?.call ?? "",
        operator: line.operator ?? profile?.operator ?? "",
        date: iso.slice(0, 10),
        time: iso.slice(11, 13) + iso.slice(14, 16),
        call: line.call.trim(),
        band: c.band ?? "",
        mode: line.mode.trim().toUpperCase(),
        mhz: formatFrequency(line.freqHz),
        rstSent: line.rstSent,
        rstRcvd: line.rstRcvd,
        exchangeSent: line.exchangeSent,
        exchangeRcvd: line.exchangeRcvd,
        theirRef: line.theirRef,
        myRef: line.myRef,
        comment: line.comment.trim(),
        satellite: line.satellite?.trim().toUpperCase() ?? "",
        mhzRx: line.satellite === undefined ? "" : formatFrequency(line.downHz ?? null),
        contest: contest?.id ?? null,
        name: "",
        grid: line.grid ?? "",
        state: "",
      }
      rows.unshift(row)
      queueRow(row, syncOn)
      showBus()
      return { kind: "saved", row }
    },
    async search(query, limit = 200, sort = null) {
      return sortRows(rows.filter((r) => finds(query, r)).map(plain), sort, logValue).slice(0, limit)
    },
    async contact(id) {
      return { id, edit: editOf(stored(id)), contest: stored(id).contest, history: history.get(id) ?? [] }
    },
    async editContact(id, edit) {
      const r = stored(id)
      const call = edit.call.trim().toUpperCase()
      if (!CALL.test(call)) return { kind: "refused", problem: { field: "call", message: `${call || "nothing"} is not a callsign` } }
      if (!/^\d{4}-?\d{2}-?\d{2}$/.test(edit.date.trim()))
        return { kind: "refused", problem: { field: "date", message: `${edit.date} is not a date` } }
      if (!/^\d{4}(\d{2})?$/.test(edit.time.trim()))
        return { kind: "refused", problem: { field: "time", message: `${edit.time} is not a UTC time` } }
      let mhz = ""
      let b = edit.band.trim().toUpperCase()
      if (edit.mhz.trim()) {
        const hz = parseFrequency(edit.mhz)
        if (hz === null || !band(hz)) return { kind: "refused", problem: { field: "mhz", message: `${edit.mhz} is not a frequency in a band` } }
        mhz = formatFrequency(hz)
        b = band(hz) ?? ""
      }
      const next: Stored = {
        ...r,
        ...edit,
        call,
        date: edit.date.trim().replace(/^(\d{4})-?(\d{2})-?(\d{2})$/, "$1-$2-$3"),
        time: edit.time.trim().slice(0, 4),
        mhz,
        band: b,
        mode: edit.mode.trim().toUpperCase(),
        grid: edit.grid.trim().toUpperCase(),
        state: edit.state.trim().toUpperCase(),
        theirRef: edit.theirRef.trim().toUpperCase(),
        myRef: edit.myRef.trim().toUpperCase(),
        satellite: edit.satellite.trim().toUpperCase(),
        mhzRx: edit.mhzRx.trim(),
        propagation: edit.satellite.trim() ? "SAT" : edit.propagation,
        myGrid: edit.myGrid.trim().toUpperCase(),
        power: edit.power.trim(),
        myAntenna: edit.myAntenna.trim(),
        myRig: edit.myRig.trim(),
        comment: edit.comment.trim(),
        leftOut: edit.leftOut,
      }
      const before = editOf(r)
      const after = editOf(next)
      const changes = (Object.keys(before) as (keyof ContactEdit)[])
        .filter((k) => before[k] !== after[k])
        .map((k) => `${k}: ${before[k] || "(none)"} → ${after[k] || "(none)"}`)
      if (!changes.length) return { kind: "unchanged" }
      Object.assign(r, next)
      record(id, "edit", changes)
      showBus()
      return { kind: "saved", row: plain(r) }
    },
    async deleteContact(id) {
      const r = stored(id)
      rows.splice(rows.indexOf(r), 1)
      deleted.unshift(r)
      for (const ids of waiting.values()) ids.delete(id)
      record(id, "delete")
      showBus()
      return plain(r)
    },
    async restoreContact(id) {
      const r = deleted.find((x) => x.id === id)
      if (!r) throw new Error("that contact is not deleted")
      deleted.splice(deleted.indexOf(r), 1)
      rows.push(r)
      queueRow(r, syncOn)
      rows.sort((a, b) => (b.date + b.time).localeCompare(a.date + a.time) || b.id - a.id)
      record(id, "restore")
      showBus()
      return plain(r)
    },
    shareLog: async () => ({
      joined: 0, added: 0, updated: 0, shared: 12, conflicts: conflicts.length, onlyHere: 2,
      computers: [{ name: "Tent 2", behind: 2 }], problems: [],
    }),
    ...previewLive(() => conflicts.length),
    ...previewScreens(),
    newActivationKey: async () => "preview.key",
    pickFolder: async () => "preview folder",
    sharedContacts: async () => ({ shared: 12, conflicts: [...conflicts] }),
    async resolveConflict(_keyFile, contact, version) {
      const at = conflicts.findIndex((c) => c.contact === contact && c.sides.some((s) => s.version === version))
      if (at < 0) throw new Error("not an open choice for this contact")
      conflicts.splice(at, 1)
      return { shared: 12, conflicts: [...conflicts] }
    },
    deletedContacts: async () => deleted.map(plain),
    syncStatus,
    autoSend: async () => auto,
    setAutoSend: async (target, on) => (auto = [...auto.filter((a) => a.target !== target), ...(on ? [{ target, held: "" }] : [])]),
    unsent: async (target) =>
      rows.filter((r) => waiting.get(target)!.has(r.id)).map((r) => ({ call: r.call, date: r.date.replaceAll("-", ""), time: r.time, band: r.band, mode: r.mode, station: profile?.call ?? "", state: "pending", error: null })),
    exportUnsent: async (target) => ({ said: `Wrote ${waiting.get(target)!.size} contacts to waiting-${target}.adi`, ids: [...waiting.get(target)!] }),
    async markSent(target, ids) {
      for (const id of ids) if (waiting.get(target)!.delete(id)) sent.set(target, (sent.get(target) ?? 0) + 1)
      return syncStatus()
    },
    async setSyncTarget(target, on) {
      if (on) syncOn.add(target)
      else syncOn.delete(target)
      return syncStatus()
    },
    async queueEarlier(target) {
      const before = waiting.get(target)!.size
      for (const r of rows) queueRow(r, [target])
      return queuedNote(SYNC_TARGETS.find(([t]) => t === target)![1], waiting.get(target)!.size - before)
    },
    retryFailed: syncStatus,
    lotwSettings: async () => lotw,
    setLotw: async (location, call) => (lotw = { ...lotw, location: location.trim(), call: call.trim().toUpperCase() }),
    chooseTqsl: async () => (lotw = { ...lotw, found: "/usr/bin/tqsl" }),
    knownStation: async (call) => (looked.has(call.trim().toUpperCase()) && lookup.on.length ? example(call) : null),
    lookUp: async (call) => {
      looked.add(call.trim().toUpperCase())
      lookup = { ...lookup, kept: looked.size }
      return example(call)
    },
    lookupSettings: async () => lookup,
    setLookup: async (settings) => (lookup = { ...settings }),
    setLookupAccount: async (source, user, secret) =>
      (lookup = {
        ...lookup,
        user: source === "qrz" && secret !== null ? user : lookup.user,
        saved: secret === null ? lookup.saved.filter((s) => s !== source) : [...new Set([...lookup.saved, source])],
      }),
    checkLookup: async () => {
      throw new Error("Lookup services are asked from the window, not the preview")
    },
    clearLookups: async () => {
      looked.clear()
      return (lookup = { ...lookup, kept: 0 })
    },
    serviceAccounts: async () => accounts,
    setAccount: async (target, call, nickname, secret) =>
      (accounts = accounts.map((a) =>
        a.target !== target ? a : { ...a, target, call: call.trim().toUpperCase(), nickname, saved: secret !== "" || (a.saved && a.call === call.trim().toUpperCase()) },
      )),
    setLotwPlace: async (location, call) => {
      const others = (lotw.others ?? []).filter((p) => p.call !== call.trim().toUpperCase())
      return (lotw = { ...lotw, others: location.trim() ? [...others, { location: location.trim(), call: call.trim().toUpperCase() }] : others })
    },
    setOtherAccount: async (target, call, secret) =>
      (accounts = accounts.map((a) => {
        const others = (a.others ?? []).filter((o) => o.call !== call.trim().toUpperCase())
        return a.target !== target ? a : { ...a, others: secret === null ? others : [...others, { call: call.trim().toUpperCase() }] }
      })),
    forgetAccount: async (target) => (accounts = accounts.map((a) => (a.target === target ? { ...a, saved: false } : a))),
    async checkAccount() {
      throw "The preview sends nothing"
    },
    async sendService() {
      throw "The preview sends nothing"
    },
    async sendLotw() {
      throw "The preview sends nothing"
    },
    async callAids(typed) {
      const t = typed.trim().toUpperCase()
      const calls = [...new Set(rows.map((r) => r.call))].sort()
      const oneApart = (a: string, b: string) => {
        if (Math.abs(a.length - b.length) > 1 || a === b) return false
        if (a.length === b.length) return [...a].filter((c, i) => c !== b[i]).length === 1
        const [s, l] = a.length < b.length ? [a, b] : [b, a]
        let i = 0
        while (i < s.length && s[i] === l[i]) i++
        return s.slice(i) === l.slice(i + 1)
      }
      const latest = rows.find((r) => r.call === t)
      const sent = rows.find((r) => r.call === t && r.exchangeRcvd && !/^\d+$/.test(r.exchangeRcvd))
      return {
        matches: t.length < 2 ? [] : [...calls.filter((c) => c === t), ...calls.filter((c) => c !== t && c.includes(t))].slice(0, 12),
        neighbours: t.length < 3 ? [] : calls.filter((c) => oneApart(t, c)).slice(0, 8),
        history: latest
          ? { call: t, name: latest.name || null, state: latest.state || null, grid: latest.grid || null, zone: null, exchange: sent?.exchangeRcvd ?? null }
          : null,
        country: null,
        mobile: null,
      }
    },
    loadCallFiles: async () => {
      throw new Error("Check-partial and call history files load in the window, not the preview")
    },
    loadCountryFile: async () => {
      throw new Error("Country files load in the window, not the preview")
    },
    async scorecard() {
      const line = (name: string, of: Stored[]): TallyRow => {
        const reach = of.flatMap((r) => {
          const [from, to] = [r.myGrid ?? "", r.grid].map((g) => parseLocator(g)?.center)
          return from && to ? [{ contact: r.id, call: r.call, km: Math.round(path(from, to).distanceKm) }] : []
        })
        reach.sort((a, b) => b.km - a.km)
        return {
          name,
          contacts: of.length,
          confirmed: 0,
          stations: new Set(of.map((r) => r.call)).size,
          farthest: reach[0] ?? null,
          nearest: reach.at(-1) ?? null,
          measured: reach.length,
        }
      }
      const by = (names: string[], key: (r: Row) => string) =>
        names.map((n) => line(n, rows.filter((r) => key(r) === n))).filter((t) => t.contacts)
      return { total: line("All", rows), bands: by(BANDS.map(([b]) => b), (r) => r.band), modes: by(["CW", "Phone", "Digital"], modeGroup) }
    },
    marathon: async () => [],
    pickFile: async (kind) => (kind === "activationKey" ? "preview.key" : null),
    builtinContests: async () => [fieldDay, cqWw].map((d) => wholeDefinition(d as Parameters<typeof wholeDefinition>[0])),
    loadContestDefinition: async () => {
      throw new Error("Contest definitions load in the window, not the preview")
    },
    async qslQueue(route, perCard) {
      const waiting = rows
        .filter((r) => qsl.get(r.id)?.sent === "Q" && (!route || qsl.get(r.id)?.route === route))
        .sort((a, b) => a.call.localeCompare(b.call) || (a.date + a.time).localeCompare(b.date + b.time))
      const cards: { call: string; via: string | null; route: QslRoute; rows: Row[] }[] = []
      for (const r of waiting) {
        const last = cards[cards.length - 1]
        const via = qsl.get(r.id)!.route
        if (last && last.call === r.call && last.route === via && last.rows.length < perCard) last.rows.push(plain(r))
        else cards.push({ call: r.call, via: null, route: via, rows: [plain(r)] })
      }
      return cards
    },
    async contactsWith(call, from, to) {
      const day = (d: string | null) => {
        if (!d?.trim()) return null
        if (!/^\d{4}-?\d{2}-?\d{2}$/.test(d.trim())) throw new Error(`${d} is not a date (YYYY-MM-DD)`)
        return d.trim().replace(/^(\d{4})-?(\d{2})-?(\d{2})$/, "$1-$2-$3")
      }
      const [lo, hi] = [day(from), day(to)]
      return rows
        .filter((r) => r.call === call.trim().toUpperCase() && (!lo || r.date >= lo) && (!hi || r.date <= hi))
        .sort((a, b) => (a.date + a.time).localeCompare(b.date + b.time))
        .map(plain)
    },
    async markQsl(ids, action) {
      let changed = 0
      for (const id of ids) {
        stored(id)
        const was = qsl.get(id) ?? { sent: "N" as const, route: "bureau" as QslRoute, rcvd: false }
        let next = was
        if (action.kind === "queue" && was.sent !== "Y" && (was.sent !== "Q" || was.route !== action.route))
          next = { ...was, sent: "Q", route: action.route }
        else if (action.kind === "unqueue" && was.sent === "Q") next = { ...was, sent: "N" }
        else if (action.kind === "sent" && was.sent !== "Y") next = { ...was, sent: "Y" }
        else if (action.kind === "received" && !was.rcvd) next = { ...was, rcvd: true }
        if (next !== was) {
          qsl.set(id, next)
          record(id, "edit", [`QSL: ${action.kind}`])
          changed++
        }
      }
      return changed
    },
    async fillContacts(ids, place) {
      let changed = 0
      for (const id of ids) {
        const r = stored(id)
        if (!looked.has(r.call) || (r.name && !place)) continue
        const result = await backend.editContact(id, { ...editOf(r), name: r.name || "Avery Example" })
        if (result.kind === "saved") changed++
      }
      return { kind: "saved", changed, unchanged: ids.length - changed }
    },
    async correctContacts(ids, fix): Promise<Corrected> {
      const out: [number, ContactEdit][] = []
      for (const id of ids) {
        const r = stored(id)
        const edit = editOf(r)
        if (fix.kind === "band") Object.assign(edit, { band: fix.band, mhz: band(parseFrequency(r.mhz)) === fix.band ? r.mhz : "" })
        else if (fix.kind === "mode") edit.mode = fix.mode
        else if (fix.kind === "myRef") edit.myRef = fix.reference
        else if (fix.kind === "shiftTime") {
          const at = new Date(`${r.date}T${r.time.slice(0, 2)}:${r.time.slice(2, 4)}:00Z`)
          const iso = new Date(at.getTime() + fix.minutes * 60_000).toISOString()
          Object.assign(edit, { date: iso.slice(0, 10), time: iso.slice(11, 13) + iso.slice(14, 16) })
        } else continue // The preview keeps no station call or operator per contact.
        if (fix.kind === "band" && !BANDS.some(([b]) => b === fix.band))
          return { kind: "refused", call: r.call, problem: { field: "band", message: `${fix.band} is not a band` } }
        out.push([id, edit])
      }
      let changed = 0
      for (const [id, edit] of out) {
        const result = await backend.editContact(id, edit)
        if (result.kind === "refused") return { kind: "refused", call: stored(id).call, problem: result.problem }
        if (result.kind === "saved") changed++
      }
      return { kind: "saved", changed, unchanged: ids.length - changed }
    },
    async findDuplicates(minutes) {
      const at = (r: Stored) => Date.parse(`${r.date}T${r.time.slice(0, 2)}:${r.time.slice(2, 4)}:00Z`)
      const sorted = [...rows].sort((a, b) => a.call.localeCompare(b.call) || a.band.localeCompare(b.band) || a.mode.localeCompare(b.mode) || at(a) - at(b))
      const groups: Stored[][] = []
      let run: Stored[] = []
      for (const r of sorted) {
        const p = run[run.length - 1]
        if (!p || p.call !== r.call || p.band !== r.band || p.mode !== r.mode || at(r) - at(p) > minutes * 60_000) {
          if (run.length > 1) groups.push(run)
          run = []
        }
        run.push(r)
      }
      if (run.length > 1) groups.push(run)
      return groups.sort((a, b) => at(a[0]) - at(b[0])).map((g) => g.map(plain))
    },
    async fetchConfirmations(source) {
      const problem = "The preview fetches nothing"
      accounts = accounts.map((a) => (a.target === source ? { ...a, problem } : a))
      throw problem
    },
    async readConfirmations() {
      // As if the report had the newest contact and one that was never logged.
      const [first] = rows
      return {
        matched: first ? 1 : 0, confirmed: first ? 1 : 0, unconfirmed: 0, unread: 0, problems: [], missing: 1, notLogged: ["K1AMXT 2026-12-20 1300 20M CW"],
        elsewhere: first ? 1 : 0, differs: first ? [{ row: plain(first), said: "STATE MA, logged CT" }] : [],
      }
    },
    importAdif: async () => "Import works in the window, not the preview",
    importCabrillo: async () => "Cabrillo import works in the window, not the preview",
    async summitChases(from, to) {
      const seen = new Set<string>()
      return rows
        .map(plain)
        .sort((a, b) => (a.date + a.time).localeCompare(b.date + b.time))
        .filter((r) => /^[A-Z0-9]+\/[A-Z]{2}-\d{3}$/.test(r.theirRef))
        .map((row) => {
          const key = `${row.date} ${row.theirRef}`
          const again = seen.has(key)
          seen.add(key)
          return { row, summit: row.theirRef, own: "", again, note: row.comment }
        })
        .filter(({ row }) => {
          const at = Date.parse(`${row.date}T${row.time.slice(0, 2)}:${row.time.slice(2, 4)}:00Z`)
          return at >= from && at < to
        })
    },
    async nearPlaces(_grid, km) {
      const at = (reference: string, name: string, lat: number, lon: number, away: number) => ({ reference, name, area: "US-CT", grid: null, altM: null, points: reference.includes("/") ? 4 : null, bonus: null, activations: null, hunted: null, closed: false, lat, lon, km: away, days: reference === "US-9998" ? 1 : 0, worked: 0 })
      return { rows: [at("US-9998", "Example Ridge", 41.55, -72.7, 3.1), at("US-9999", "Example Trail", 41.6, -72.65, 6.4), at("W1/AA-001", "Example Peak", 41.8, -72.9, 34)].filter((p) => p.km <= km), more: false }
    },
    chanceMap: async () => ({
      hour: now().getUTCHours(), counted: 1204, rough: 310,
      squares: [[-80, 40, 0.6], [-90, 40, 0.5], [-120, 35, 0.2], [0, 50, 0.4], [10, 50, 0.45], [10, 45, 0.2], [20, 60, 0.15], [130, 35, 0.12], [-50, -25, 0.05], [140, -35, 0.03]].map(([west, south, sure]) => ({ west: west!, south: south!, bands: [{ band: "20M", worked: Math.round(sure! * 40), active: 40, sure: sure! }] })),
    }),
    antennaInUse: async () => antenna,
    useAntenna: async (name) => {
      antenna = name.trim() || null
      if (antenna && !antennas.some(([n]) => n === antenna)) antennas = [[antenna, 0], ...antennas]
    },
    compareAntennas: async (first) => {
      const row = (band: string, continent: string | null, stations: number, median: number, low: number, high: number) => ({ band, continent, stations, pairs: stations * 2 + 1, median: first === "Beam" ? median : -median, low: first === "Beam" ? low : -high, high: first === "Beam" ? high : -low })
      const both = ["Beam", "Wire"].every((n) => antennas.some(([known]) => known === n))
      return { current: antenna, known: antennas, rows: both ? [row("20M", null, 31, 4.5, 2, 7), row("20M", "EU", 19, 6, 4, 8), row("20M", "NA", 12, 0.5, -2, 3), row("40M", null, 4, -3, -5, -1)] : [] }
    },
    forgetAntennas: async () => {
      antenna = null
      antennas = []
    },
    async bestBands(to) {
      const hours = (peak: number, most: number) => Array.from({ length: 24 }, (_, h) => ({ worked: Math.max(0, most - 2 * Math.abs(h - peak)), active: h > 5 ? 14 : 3 }))
      return {
        place: to, hour: 14, counted: 1204, there: 61, away: 12, unplaced: 0,
        bands: [
          { band: "15M", hours: hours(14, 9), sure: 0.5, heardMe: 2, heardMeMin: 25, heardHere: 4, heardHereMin: 3 },
          { band: "20M", hours: hours(17, 12), sure: 0.3, heardMe: 0, heardMeMin: null, heardHere: 1, heardHereMin: 190 },
          { band: "40M", hours: hours(23, 7), sure: 0, heardMe: 0, heardMeMin: null, heardHere: 0, heardHereMin: null },
        ],
        years: [{ year: 2026, bands: { "15M": { worked: 12, active: 60 }, "20M": { worked: 20, active: 90 } } as Record<string, Days> }, { year: 2025, bands: { "20M": { worked: 9, active: 88 }, "40M": { worked: 3, active: 30 } } as Record<string, Days> }],
      }
    },
    async outings() {
      const found = new Map<string, Row[]>()
      for (const row of rows.map(plain)) {
        for (const reference of ownRefs(row.myRef)) {
          const key = `${row.date} ${reference}`
          found.set(key, [...(found.get(key) ?? []), row])
        }
      }
      return [...found].sort(([a], [b]) => b.localeCompare(a)).map(([key, of]) => {
        const [date, reference] = key.split(" ")
        const some = [...of].sort((a, b) => a.time.localeCompare(b.time))
        const list = (pick: (r: Row) => string) => [...new Set(some.map(pick))]
        return {
          date, reference, call: profile?.call ?? "", name: null, summit: reference.includes("/"), contacts: some.length, counted: some.length,
          stations: list((r) => r.call).length, both: some.filter((r) => r.theirRef).length, bands: list((r) => r.band), modes: list((r) => r.mode),
          first: some[0].time, last: some.at(-1)!.time, bestHour: some.length,
          timesMs: some.map((r) => Date.parse(`${r.date}T${r.time.slice(0, 2)}:${r.time.slice(2, 4)}:00Z`)),
        }
      })
    },
    exportOutings: async (chosen) => `Saved ${chosen.length} files, in the window only`,
    exportChases: async (lines) => `Saved ${lines.length} contacts to sota-chaser.csv`,
    exportFinal: async () => { throw "not checked to hold the same: Tent 3. Wait until every computer is here and has everything, or remove one that is gone for good" },
    exportAdif: async () => "Export works in the window, not the preview",
    busView: async () => bus,
    async onBus(listen) {
      busListeners.add(listen)
      return () => busListeners.delete(listen)
    },
    onLogged: async () => () => {},
    isOffline: async () => offline,
    facts: async () => ({ version: "0.1.0", os: "preview", arch: "browser", contacts: rows.length, path: "" }),
    showLogFile: async () => { throw new Error("The preview has no file") },
    diagnosis: async () => ({ file: "The preview has no file", problem: null, lines: noted }),
    noteDiagnosis: async (text) => { noted.push(`${new Date().toISOString().slice(0, 19)}Z INFO  window: ${text}`) },
    showDataFolder: async () => { throw new Error("The preview has no folder") },
    saveReport: async () => { throw new Error("The preview saves nothing") },
    setOffline: async (off) => {
      offline = off
      tellOffline(off)
    },
    updates: {
      look: async () => version,
      check: async () => (version = { ...version, checked_ms: Date.now() }),
      set: async (on, test) => (version = { ...version, on, test }),
      skip: async () => version,
      get: async () => version,
      install: async () => {},
      open: async () => {},
    },
    onUpdates: async () => () => {},
    onOffline: async (listen) => {
      tellOffline = listen
      return () => {}
    },
    async onDecodes(listen) {
      decodeListeners.add(listen)
      return () => decodeListeners.delete(listen)
    },
    recentDecodes: async () => (bus.spotsOn ? bus.spots.flatMap((s) => (s.decode ? [s.decode] : [])) : []),
    async connectCluster() { throw Error("Clusters require the desktop app") },
    async disconnectCluster() {},
    async postToCluster() {},
    async postSpot() { throw Error("The preview sends nothing") },
    async clearSpots() {
      bus = { ...bus, spots: [] }
      showBus()
    },
    async dropDraft(id) {
      bus = { ...bus, drafts: bus.drafts.filter((d) => d.id !== id) }
      showBus()
    },
    // The preview starts no programs. It shows what the panel would.
    scriptStatus: async () => script,
    chooseScript: async () => (script = { ...NO_SCRIPT, path: "/home/op/alert.sh" }),
    forgetScript: async () => (script = NO_SCRIPT),
    setScript: async (on, { cluster, suite, parks }) => (script = { ...script, on, cluster, suite, parks }),
    async runScript(_, test) {
      if (script.on || test) script = { ...script, runs: [{ atMs: Date.now(), problem: "the preview starts no programs" }, ...script.runs] }
    },
    async setHunt() {},
    async setCounted({ station, grid }) {
      // The preview only shows what would be left out. Its awards count everything.
      const wanted = station.trim().toUpperCase()
      const out = rows.filter((r) => wanted && r.station.toUpperCase() !== wanted).map((r) => ({ why: r.station ? "another station call" : "no station call in the record", row: plain(r) }))
      if (grid && !/^[A-R]{1,2}/i.test(grid)) throw `invalid grid \`${grid}\``
      return { total: rows.length, excluded: out.length, rows: out, stations: [...new Set(rows.map((r) => r.station).filter(Boolean))].sort(), grids: [] }
    },
    async setBusSpots(on) {
      const spots = on ? previewSpots(now().getTime()) : []
      // As if the operator picked the first one in FathomCW.
      const drafts = spots.slice(0, 1).map((spot) => ({ id: `fathomcw/${spot.heardMs}`, spot: { ...spot, reporter: "fathomcw" } }))
      const decoders = on ? [{ program: "WSJT-X", dialHz: 14_074_000, mode: "FT8", myCall: "N0CALL", dxCall: "W1AMXT", txEnabled: true, transmitting: false, txMessage: "W1AMXT N0CALL FN31", periodS: 0 }] : []
      const heard = spots.filter((s) => s.mode === "CW" || s.mode === "SSB").map((s, i) => ({ freqHz: s.freqHz, mode: s.mode, snr: i % 2 ? null : 14 }))
      const receivers = on ? [{ client: "fathomsdr-hunt", name: "Loop", signals: heard }] : []
      bus = { ...bus, spotsOn: on, spots, drafts, decoders, receivers }
      for (const listen of decodeListeners) listen(spots.flatMap((s) => (s.decode ? [s.decode] : [])))
      hear()
      showBus()
    },
    async setHistory(on) {
      bus = { ...bus, historyOn: on }
      hear()
      showBus()
    },
    async activity(query, kind = "") {
      const contacts = (await backend.search(query)).map((r): ActivityRow => ({
        contact: r.id, happened: null, at: `${r.date} ${r.time}`, since: null, call: r.call, mhz: r.mhz, band: r.band, mode: r.mode, heardBy: "", comment: r.comment,
      }))
      return [...contacts, ...heardFor(query)].filter((r) => isKind(r, kind)).sort((a, b) => b.at.localeCompare(a.at))
    },
    async heardDay(fromMs) {
      const stays = (bus.historyOn ? bus.spots : []).map((s): Stay => ({
        call: s.call, mhz: s.mhz, band: s.band, mode: s.mode, source: s.sources[0], reporter: s.reporter, firstMs: s.heardMs - 1_200_000, lastMs: s.heardMs,
      }))
      return { stays: stays.filter((s) => s.lastMs >= fromMs && s.firstMs < fromMs + 86_400_000), cut: false }
    },
    async spaceWeather() {
      const at = now().getTime()
      const day = (n: number) => new Date(at + n * 86_400_000).toISOString().slice(0, 10)
      const three = Math.floor(at / 10_800_000) * 10_800_000 - 10_800_000
      return {
        flux: 151, sunspots: 90, day: day(-1), aIndex: 48, issued: null, problems: [], fetchedMs: at,
        kp: [{ from: `${new Date(three).toISOString().slice(0, 19)}Z`, kp: 5.67 }],
        now: { day: day(0), r: 0, s: 0, g: 2 }, next: [{ day: day(1), r: null, s: null, g: 1 }],
      }
    },
    async aurora() {
      // An oval around each magnetic pole, made up.
      const strips: [number, number, number, number][] = []
      for (const side of [1, -1]) for (let lat = 55; lat < 80; lat++) for (let lon = -180; lon < 180; lon += 5) {
        const off = Math.abs(lat - 67 + side * 7 * Math.cos(((lon + 70) * Math.PI) / 180))
        if (off < 6) strips.push([off < 1.5 ? 2 : off < 3.5 ? 1 : 0, side * lat, lon, lon + 4])
      }
      return { at: now().toISOString(), strips, fetchedMs: now().getTime() }
    },
    async radar() {
      // A line of showers, made up.
      const boxes: [number, number, number, number, number][] = []
      for (let n = 0; n < 40; n++) {
        const [south, west] = [340 + n * 2, -900 + n * 3]
        boxes.push([0, south, south + 2, west - 12, west - 4], [1, south, south + 2, west - 4, west + 3], [0, south, south + 2, west + (n % 7 === 0 ? 5 : 3), west + 9])
        if (n % 7 === 0) boxes.push([2, south, south + 2, west + 3, west + 5])
      }
      return { at: `${new Date(now().getTime() - 240_000).toISOString().slice(0, 19)}Z`, boxes, fetchedMs: now().getTime() }
    },
    async streetTile(z, x, y) {
      // An island with two roads and a town in every piece, made up.
      const part = (field: number, bytes: number[]): number[] => [field * 8 + 2, ...(bytes.length < 128 ? [bytes.length] : [(bytes.length % 128) + 128, bytes.length >> 7]), ...bytes]
      const text = (field: number, of: string) => part(field, [...new TextEncoder().encode(of)])
      const layer = (name: string, kind: number, shape: number[], tags: [string, string][]) =>
        part(3, [...text(1, name), ...part(2, [...part(2, tags.flatMap((_, n) => [n, n])), 24, kind, ...part(4, shape)]), ...tags.flatMap(([key]) => text(3, key)), ...tags.flatMap(([, value]) => part(4, text(1, value))), 40, 100, 120, 2])
      return new Uint8Array([
        ...layer("water", 3, [9, 0, 0, 26, 200 % 128 + 128, 1, 0, 0, 20, 199 % 128 + 128, 1, 0, 15], [["class", "lake"]]),
        ...layer("transportation", 2, [9, 0, 100, 18, 120, 20, 80, 19], [["class", "motorway"]]),
        ...layer("transportation", 2, [9, 100, 30, 10, 40, 100], [["class", "primary"]]),
        ...layer("place", 1, [9, 120, 120], [["class", "town"], ["name", `Example ${z}/${x}/${y}`]]),
      ])
    },
    streets: async () => ({ areas: streetAreas, shown: 1_240_000, going: null }),
    keepStreets: async (name) => {
      const id = Math.max(0, ...streetAreas.map((a) => a.id)) + 1
      streetAreas = [...streetAreas, { id, name: name.trim(), have: 412, of: 412, bytes: 21_300_000 }]
      return { id, cut: 0, stopped: false, problem: null }
    },
    completeStreets: async (id) => {
      streetAreas = streetAreas.map((a) => (a.id === id ? { ...a, have: a.of } : a))
      return { id, cut: 0, stopped: false, problem: null }
    },
    stopStreets: async () => {},
    forgetStreets: async (id) => { streetAreas = streetAreas.filter((a) => a.id !== id) },
    async usable() {
      // More where the sun is high, made up.
      const at = now()
      const noon = 180 - (at.getUTCHours() + at.getUTCMinutes() / 60) * 15
      const up = Array.from({ length: 72 * 72 }, (_, n) => {
        const [lon, lat] = [(n % 72) * 5 - 177.5, Math.floor(n / 72) * 2.5 - 88.75].map((d) => (d * Math.PI) / 180) as [number, number]
        return Math.round(30 + 80 * Math.max(0, Math.cos(lat) * Math.cos(lon - (noon * Math.PI) / 180)))
      })
      return { at: `${new Date(at.getTime() - 1_500_000).toISOString().slice(0, 19)}Z`, up, far: up.map((n) => Math.round(n * 3.1)), fetchedMs: at.getTime() }
    },
    async sun(view) {
      const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128"><rect width="128" height="128"/><circle cx="64" cy="60" r="40" fill="#c8701e"/><circle cx="50" cy="52" r="4" fill="#fff2c0"/><text x="64" y="122" font-size="7" fill="#fff" text-anchor="middle">Made up, ${Number(view)} angstroms</text></svg>`
      return { view, picture: `data:image/svg+xml,${encodeURIComponent(svg)}`, fetchedMs: now().getTime() }
    },
    async fetchReception(call, side) {
      const at = new Date().toISOString().slice(0, 16).replace("T", " ").replace(/:(?=\d\d$)/, "")
      const [sender, receiver] = side === "by" ? ["K1ABD", call] : [call, "K1ABD"]
      heard.push({ contact: null, happened: null, at, since: null, call: sender, mhz: "14.07521", band: "20M", mode: "FT8", heardBy: `${receiver} · PSK Reporter`, comment: "-12 dB, heard in FN31" })
      return { reports: 1, oldestMs: Date.now() - 3_000_000 }
    },
    heardAround: async (grid) => ({
      grid: grid.slice(0, 4).toUpperCase(), atMs: now().getTime(),
      stations: ["20M", "20M", "20M", "40M", "10M"].map((band, n) => ({ band, mode: n === 2 ? "CW" : "FT8", call: ["K1ABC", "K1ABD", "W1AMXT", "K1ABC", "W1AMXY"][n] })),
    }),
    heardWhere: async () => {
      const at = now().getTime()
      const one = (n: number, reporter: string, grid: string, band = "20M", db = -12): HeardWhere => ({ reporter, grid, db, freqHz: band === "20M" ? 14_075_210 : 7_075_000, band, mode: "FT8", atMs: at - n * 60_000 })
      return [one(2, "K1ABD", "FN31PR"), one(4, "K1ABD", "FN31PR", "40M", -3), one(5, "W1AMXT", "FN42"), one(9, "W1AMXY", "IO91", "20M", -20), one(12, "K1ABD", "FN31PR", "20M", -15)]
    },
    heardIn: async () => [],
    heardMe: async (call) => heard.filter((r) => r.call === call).map((r) => [r.heardBy.split(" ")[0]!, r.band]),
    setParks: async (on) => {
      const at = now().getTime()
      const spots: SpotRow[] = [{ call: "K1ABD", freqHz: 14_044_200, mhz: "14.0442", band: "20M", mode: "CW", sources: ["pota"], reporter: "W1AMXT", comment: "599 in CT", heardMs: at - 90_000, dupe: false, needs: ["new park"], activations: [{ program: "POTA", reference: "US-9999", name: "Example Park", grid: "FN31PR", status: "new" }] }]
      bus = { ...bus, parksOn: on, spots: [...bus.spots.filter((s) => !s.sources.includes("pota")), ...(on ? spots : [])] }
      showBus()
    },
    setFlora: async (on) => {
      const spots: SpotRow[] = [{ call: "W1AMXT", freqHz: 7_024_000, mhz: "7.0240", band: "40M", mode: "CW", sources: ["wwff"], reporter: "K1ABD", comment: "", heardMs: now().getTime() - 60_000, dupe: false, needs: ["new WWFF area"], activations: [{ program: "WWFF", reference: "KFF-9998", name: "Example Ridge", grid: "FN31PQ", status: "new" }] }]
      bus = { ...bus, floraOn: on, spots: [...bus.spots.filter((s) => !s.sources.includes("wwff")), ...(on ? spots : [])] }
      showBus()
    },
    floraFeed: async () => ({ on: bus.floraOn === true, fetchedMs: now().getTime() - 40_000, problem: "" }),
    parksFeed: async () => {
      const at = Math.floor(now().getTime() / 3_600_000) * 3_600_000
      const plan = (call: string, reference: string, hours: number, frequencies: string): PlannedPark => ({ call, reference, name: "Example Park", area: "US-CT", startMs: at + hours * 3_600_000, endMs: at + (hours + 3) * 3_600_000, frequencies, comment: "" })
      return { on: true, fetchedMs: now().getTime() - 40_000, problem: "", planned: [plan("K1ABC", "US-9998", -1, "14.044"), plan("W1AMXY", "US-9997", 20, "40m, 20m")] }
    },
    phones: async () => phones,
    setPhone: async (service, on, { cluster, suite, parks }) => (phones = phones.map((p) => (p.service === service ? { ...p, on, cluster, suite, parks } : p))),
    setPhoneAccount: async (service) => (phones = phones.map((p) => (p.service === service ? { ...p, saved: true } : p))),
    forgetPhone: async (service) => (phones = phones.map((p) => (p.service === service ? { ...p, on: false, saved: false } : p))),
    testPhone: async () => { throw Error("The preview sends nothing") },
    alertPhones: async () => {},
    lists: async () => lists,
    fetchList: async (kind) => (lists = lists.map((l) => (l.kind === kind ? { ...l, rows: 1234, fetchedMs: Date.now() } : l))),
    readList: async (kind) => (lists = lists.map((l) => (l.kind === kind ? { ...l, rows: 42, fetchedMs: Date.now() } : l))),
    forgetList: async (kind) => (lists = lists.map((l) => (l.kind === kind ? { ...l, rows: 0, fetchedMs: 0 } : l))),
    keepListFresh: async (kind, on) => (lists = lists.map((l) => (l.kind === kind ? { ...l, fresh: on } : l))),
    members: async (calls) => (lists.some((l) => l.kind === "lotw" && l.rows) ? Object.fromEntries(calls.filter((c) => c.startsWith("K1A")).map((c) => [c, { lotw: "2026-12-01", eqsl: true, clublog: null, oqrs: c === "K1ABC" }])) : {}),
    askForCard: async () => { throw Error("The preview opens no pages") },
    place: async (reference) => (reference === "W1/AA-001" ? { reference, name: "Example Peak", area: "Example Hills, Example", grid: "FN31SM", altM: 500, points: 4, bonus: 3, activations: 7, hunted: null, closed: false } : reference.startsWith("US-999") ? { reference, name: "Example Park", area: "US-CT", grid: "FN31SL", altM: null, points: null, bonus: null, activations: null, hunted: 3, closed: false } : null),
    placeNames: async (references) => Object.fromEntries(references.filter((r) => r.startsWith("US-999")).map((r) => [r, "Example Park"])),
    async forgetHeard(query, kind = "") {
      const gone = heardFor(query).filter((r) => isKind(r, kind))
      heard = heard.filter((r) => !gone.includes(r))
      return gone.length
    },
    qsy: async () => "copied",
    tuneOther: async () => false,
    fillDecoder: async () => {},
    radioHolder: async () => radioHolder,
    setRadioHolder: async (settings) => (radioHolder = { ...radioHolder, ...settings }),
    logFiles: async () => files,
    async changeLogFile(file, act) {
      const name = file.name || "wsjtx_log"
      const others = files.files.filter((f) => f.path !== file.path)
      const old = files.files.find((f) => f.path === file.path)
      const held = act === "load" ? { contacts: 12, missing: 3 } : act === "unload" ? { contacts: null, missing: 0 } : { contacts: old?.contacts ?? null, missing: act === "add" ? 0 : old?.missing ?? 0 }
      const next = { unread: 0, readMs: null, problem: null, service: old?.service ?? null, fetchedMs: old?.fetchedMs ?? null, ...file, name, ...held }
      files = {
        ...files,
        files: act === "forget" ? others : [...others, next].sort((a, b) => a.path.localeCompare(b.path)),
        found: files.found.filter((f) => f.path !== file.path),
        said: act === "add" ? `Added 3 contacts from ${name}` : "",
      }
      return files
    },
    async fetchLogbook(service) {
      const name = service === "qrz" ? "QRZ Logbook" : "Club Log"
      const path = `/home/op/fathomlogger.logfiles.d/${service}.adi`
      const copy = { path, name, atStart: true, onConnect: false, onChange: false, toolbar: false, add: false, send: false, contacts: 412, missing: 5, unread: 0, readMs: now().getTime(), problem: null, service, fetchedMs: now().getTime() }
      files = { ...files, files: [...files.files.filter((f) => f.path !== path), copy], said: "" }
      return files
    },
    async chooseLogFile() {
      return backend.changeLogFile({ path: "/home/op/old.adi", name: "old", atStart: true, onConnect: false, onChange: true, toolbar: false, add: false, send: false }, "keep")
    },
    readLogFiles: async () => null,
    contestLog: async () => contestLog,
    setContestLog: async (settings) => (contestLog = { ...contestLog, ...settings }),
    programs: async () => programs,
    setPrograms: async (next) => (programs = next.map((p) => ({ sent: 0, problem: "", ...programs.find((o) => o.address === p.address), ...p }))),
    tellAgain: async () => {
      throw new Error("Other programs are told from the window, not the preview")
    },
    setBackup: async (on, folder) => (files = { ...files, backup: on ? `${folder ?? "/home/op"}/fathomlogger-backup.adi` : null }),
    chooseBackup: async () => backend.setBackup(true, "/media/card"),
    restoreBackup: async () => ({ ...files, said: "This log has everything in the backup" }),
    makeRecovery: async ({ folder, programs, countries }) => ({ folder: `${folder}/FathomLogger recovery 2026-12-25`, contacts: rows.length, lacks: 0, station: "K1AMXT", countries: !!countries, lists: ["parks"], programs: programs ? ["fathomlogger_amd64.deb"] : [], damaged: [] }),
    checkRecovery: async (folder) => ({ folder, contacts: null, lacks: 0, station: "K1AMXT", countries: false, lists: ["parks"], programs: [], damaged: ["log.adi"] }),
    takeRecovery: async () => ({ said: "This log already had every contact", countries: null }),
    backupProblem: async () => null,
    pointAntenna: async () => { throw "The preview asks no station to point an antenna" },
    async setOnTop() {},
    voiceView: async () => (voice = { ...voice, listening: voice.on && !!voice.radio, level: voice.on && voice.radio ? { peakDb: -14 - Math.random() * 8, meanDb: -28, clipped: 0 } : quiet, past: voice.on && voice.radio ? Math.min(voice.minutes * 60, voice.past + 0.3) : 0, clips: clips.length }),
    voiceDevices: async () => ({ inputs: ["USB Audio CODEC", "Headset"], outputs: ["USB Audio CODEC", "Desk speakers"] }),
    playSound: async () => {},
    quietSounds: async () => {},
    setVoiceTape: async (on) => {
      voice = { ...voice, tapeSince: on ? Date.now() : null, tape: { ...voice.tape, running: on } }
      return voice
    },
    setVoice: async (settings) => {
      if (settings.speaker && settings.speaker === settings.radio) throw "that speaker is the radio's sound card. Choose your own"
      // As if a voice sender ran, once there is something to hear.
      bus = { ...bus, voice: settings.on ? { sending: "", vox: "off", microphone: true, problem: "", byHand: false, takesHand: true } : null }
      showBus()
      return (voice = { ...voice, ...settings })
    },
    setVoiceProfile: async (operator, profile) => (voice = { ...voice, profiles: { ...voice.profiles, [operatorKey(operator)]: profile } }),
    chooseVoiceReader: async (model) => (voice = { ...voice, [model ? "model" : "reader"]: model ? "/home/op/speech.bin" : "/usr/bin/whisper-cli" }),
    forgetVoiceReader: async () => (voice = { ...voice, reader: null, model: null }),
    voicePlay: async () => {
      throw "The preview has no sound"
    },
    async voiceAttend() {},
    voiceStop: async () => {
      if (voice.recording !== null) voice = { ...voice, recording: null, take: 3.2 }
    },
    voiceRecord: async () => {
      voice = { ...voice, recording: 1, take: null, micLevel: { peakDb: -10, meanDb: -24, clipped: 0 } }
    },
    voiceMessages: async (operator) => voiceMessages[operatorKey(operator)] ?? [],
    voiceMessage: async (operator, name, save) => {
      const key = operatorKey(operator)
      const rest = (voiceMessages[key] ?? []).filter((m) => m.name !== name)
      voice = { ...voice, take: null }
      return (voiceMessages[key] = save ? [...rest, { name, seconds: 3.1 }] : rest)
    },
    voiceClips: async () => clips,
    keepClip: async (seconds, about) => {
      const clip: Clip = { ...about, id: String(clips.length + 1), atMs: Date.now() - seconds * 1000, seconds, keep: false, text: "" }
      clips = [clip, ...clips]
      return clip
    },
    changeClip: async (id, keep) => (clips = keep === null ? clips.filter((c) => c.id !== id) : clips.map((c) => (c.id === id ? { ...c, keep } : c))),
    readOutClip: async (id) => {
      const text = "CQ contest kilo one alfa bravo charlie, you are five nine zero five"
      clips = clips.map((c) => (c.id === id ? { ...c, text } : c))
      return text
    },
    sendMessage: async () => ({ kind: "refused", problem: "The preview sends nothing; messages go out from the window" }),
    async armVox(on, renew, _operator, byHand = false, talk = false) {
      const was = bus.voice
      if (renew && (!was?.byHand || was.vox === "off" || (was.vox === "open") === talk)) return
      bus = { ...bus, voice: { sending: "", vox: renew ? (talk ? "open" : "armed") : on ? "armed" : "off", microphone: true, problem: "", byHand: renew || (on && byHand), takesHand: true } }
      showBus()
    },
    changeMessage: async () => false,
    stopMessages: async () => false,
    async setMarkers() {},
    async stationPicked() {},
    recordings: async () => [
      { id: "1", bytes: 13_230_044, file: "/home/op/Recordings/RS-44.wav", kind: "audio", from: "FathomSatellite", start_ms: Date.parse("2026-11-28T10:05:00Z"), seconds: 754, freq_hz: 435_640_000, mode: "USB", note: "RS-44" },
      { id: "2", bytes: null, file: "/media/disk/20m.sigmf-data", kind: "iq", from: "FathomSDR", start_ms: Date.parse("2026-11-27T14:00:00Z"), seconds: 3600, freq_hz: 14_050_000 },
    ],
    async forgetRecording() {},
    showRecording: async () => { throw "The preview shows no files" },
    async tellContest() {},
    async startPractice(seed) {
      localStorage.setItem(PRACTICE_KEY, JSON.stringify(seed))
      window.open("?practice", "_blank")
    },
  }
  return backend
}

const PRACTICE_KEY = "fathomlogger.preview.practice"

/** The seed that a practice in the preview was opened with. */
export function previewPractice(): PracticeSeed | null {
  if (location.search !== "?practice") return null
  return JSON.parse(localStorage.getItem(PRACTICE_KEY) ?? "null") as PracticeSeed | null
}

/** A pretend network. The first code brings a second computer that asks to join. */
/** One screen asks a few seconds after the code was opened. What it would show is kept on `window`. */
function previewScreens() {
  let view: ScreensView | null = null
  let page: PageLog = "nothing"
  let looks = 0
  let video: VideoView | null = null
  let tvs: VideoTv[] = []
  return {
    async videoStart(_setup: VideoShape, address: string, fresh: boolean) {
      tvs = []
      const at = `http://${address}/${fresh ? "5a0c7714be92d3f8610ab4c9" : "3f9a2b7c5d1e8046aa93c27f"}`
      video = { stream: `${at}/map.ts`, list: `${at}/map.m3u8`, watching: 1, problem: null }
    },
    videoAddresses: async () => ["192.168.1.20"],
    videoLook: async () => [
      { id: "uuid:1", name: "Living room", model: "Example TV 55", address: "192.168.1.40" },
      { id: "uuid:2", name: "Shack monitor", model: "", address: "192.168.1.41" },
    ],
    async videoPlay(id: string) {
      tvs = [...tvs.filter((t) => t.id !== id), { id, name: id === "uuid:1" ? "Living room" : "Shack monitor", doing: "playing" }]
    },
    videoTvs: async () => tvs,
    async videoTvStop(id: string | null) {
      tvs = tvs.filter((t) => id !== null && t.id !== id)
    },
    async videoStop() {
      video = null
      tvs = []
    },
    videoView: async () => video,
    async videoShow(picture: string) {
      const kept = window as unknown as { previewVideo?: string }
      kept.previewVideo = picture
    },
    async radiosLook() {
      return { chosen: null, radios: [], problem: null }
    },
    async radiosChoose() {},
    stationIdentity: async () => ({ call: "N0CALL", grid: "FN31pr", height_m: 120 }),
    pageLog: async () => page,
    async pageLogAllow(may: PageLog) {
      page = may
    },
    async screensStart(address: string) {
      const own = address.startsWith("127.")
      view = { address: `${own ? "http" : "https"}://${address}/`, fingerprint: own ? null : "9F2C 41B7 0D3E 88A1 5C60 F7D2 1E94 B38A", problem: null, invitation: null, asking: [], screens: [] }
    },
    async screensStop() {
      view = null
    },
    async screensView() {
      looks += 1
      if (view?.invitation && looks > 2) view = { ...view, invitation: null, asking: [{ id: "1", name: "Living room", from: "192.168.1.40" }] }
      return view
    },
    screensAddresses: async () => ["127.0.0.1:7340", "192.168.1.20:7340"],
    async screensShow(map: string | null, spots: ScreenLine[]) {
      const kept = window as unknown as { previewScreen?: { map: string; spots: ScreenLine[] } }
      kept.previewScreen = { map: map ?? kept.previewScreen?.map ?? "", spots }
    },
    async screensInvite(open: boolean) {
      looks = 0
      if (view) view = { ...view, invitation: open ? { code: "K7MQ4R2X", seconds: 600 } : null }
    },
    async screensDecide(id: string, accept: boolean) {
      if (!view) return
      const added = view.asking.filter((a) => accept && a.id === id).map((a) => ({ id, name: a.name, show: "both" as const, here: true }))
      view = { ...view, asking: view.asking.filter((a) => a.id !== id), screens: [...view.screens, ...added] }
    },
    async screensChoose(id: string, show: ScreenShow) {
      if (view) view = { ...view, screens: view.screens.map((s) => (s.id === id ? { ...s, show } : s)) }
    },
    async screensRemove(id: string) {
      if (view) view = { ...view, screens: view.screens.filter((s) => s.id !== id) }
    },
  }
}

function previewLive(conflicts: () => number) {
  const print = "9F2C 41B7 0D3E 88A1 5C60 F7D2 1E94 B38A 6A05 C3EF 7712 04DB E8B9 2F56 A0CD 913B"
  const fresh = (): LiveView => ({
    state: "open", problem: null, address: "", fingerprint: print, lead: "", invitation: null, asking: [], computers: [],
    shared: 12, onlyHere: 12, conflicts: conflicts(), verified: false, changes: 0, direct: false, passed: [], keyFile: null,
  })
  let view: LiveView | null = null
  let looks = 0
  return {
    async liveStart(setup: LiveSetup) {
      looks = 0
      const direct = setup.way === "direct"
      const open = setup.way === "lead" || (direct && setup.keyFile !== null)
      view = { ...fresh(), direct, address: setup.address || "192.168.1.20:7330", lead: open ? setup.label : "Lead tent", state: open ? "open" : "waiting" }
    },
    async liveStop() {
      view = null
    },
    async liveView() {
      looks += 1
      if (view?.state === "waiting" && looks > 2) {
        const other = { id: "2", name: "Tent 3", behind: 2, heard: 95, own: false }
        const own = view.direct ? [] : [{ id: "1", name: "This one", behind: 0, heard: 0, own: true }]
        const spot = { call: "K1ABC/P", freqHz: 14_062_000, mode: "CW", grid: null, places: [{ program: "SOTA", reference: "W1/XX-001" }], comment: "" }
        view = { ...view, state: view.direct ? "open" : "together", onlyHere: 0, keyFile: "preview.key", computers: [...own, { ...other, heard: 2 }], passed: [{ id: "1", from: "Tent 3", spot }] }
      }
      if (view?.invitation && looks > 2) view = { ...view, invitation: null, asking: [{ id: "1", name: "Tent 2", from: "192.168.1.31" }] }
      return view && { ...view, conflicts: conflicts() }
    },
    async liveNudge() {},
    liveAddresses: async () => ["192.168.1.20:7330"],
    async liveInvite(open: boolean) {
      looks = 0
      if (view) view = { ...view, invitation: open ? { code: "K7MQ4R2X", seconds: 600 } : null }
    },
    async liveDecide(id: string, accept: boolean) {
      if (!view) return
      const joined = view.asking.filter((a) => accept && a.id === id).map((a) => ({ id, name: a.name, behind: 0, heard: 1, own: false }))
      view = { ...view, asking: view.asking.filter((a) => a.id !== id), computers: [...view.computers, ...joined], onlyHere: joined.length ? 0 : view.onlyHere }
    },
    async liveRemove(id: string) {
      if (view) view = { ...view, computers: view.computers.filter((c) => c.id !== id), onlyHere: 12 }
    },
    async livePass() {},
    async livePutAway(id: string) {
      if (view) view = { ...view, passed: view.passed.filter((p) => p.id !== id) }
    },
    liveLook: async () => print,
    async liveJoin({ code }: { code: string }) {
      if (code.replace(/[\s-]/g, "").length !== 8) throw new Error("This code is wrong or no longer works")
    },
    async liveLeave() {
      view = null
    },
  }
}
