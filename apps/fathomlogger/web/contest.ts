// The contest the entry line is logging into, kept by the page between runs.
// The logbook scores it; this file only stores the setup and words the readouts.

import type { BandChangeLimit, Claim, Claims, Condition, ContestCheck, ContestDates, ContestDefinition, ContestRates, ContestSetup, ContestView, Multiplier, PlacePoints, ScoreRule } from "./api.ts"

export const CONTEST_KEY = "fathomlogger.contest"

export const MULTIPLIERS: readonly (readonly [Multiplier, string])[] = [
  ["none", "None"],
  ["dxcc", "DXCC entity"],
  ["state", "US state"],
  ["grid", "Grid square"],
  ["county", "County"],
  ["exchange", "Each exchange"],
]

const MULTIPLIER_WORDS: Record<Multiplier, string> = {
  none: "none",
  dxcc: "DXCC",
  state: "state",
  grid: "grid",
  county: "county",
  "us-county": "county",
  exchange: "exchange",
  country: "country",
  zone: "CQ zone",
  section: "section",
  location: "state, province or country",
  prefix: "prefix",
  list: "place",
  field: "grid field",
  subsquare: "six-character locator",
  itu: "ITU zone",
  call: "station",
  area: "call area",
  "first-area": "call area",
  continent: "continent",
  "last-character": "last letter of the call",
  "area-character": "call area with the last letter of the call",
  region: "region, by the call",
  "own-grid": "each square you operate from",
}

export const NO_CLAIMS: Claims = { power: null, objectives: [], bonuses: {} }

/** A definition with everything it leaves out, as the logbook fills it. */
export function wholeDefinition(d: Partial<ContestDefinition> & { id: string }): ContestDefinition {
  return {
    name: null, exchange: [], pointsPerQso: 1, points: {}, dupe: "band-mode", rover: false, offMinutes: null, rules: null, report: true,
    placePoints: null, bandPoints: [], bands: [], modes: [], notModes: [], threeModes: false, dates: [], onTime: [], ...d,
    multipliers: (d.multipliers ?? []).map((m) => ({ ...m, per: m.per ?? "contest" })),
    bandChanges: d.bandChanges ?? [],
    serialPerBand: d.serialPerBand ?? [],
    parts: (d.parts ?? []).map((p) => ({ ...p, letters: p.letters ?? "", also: p.also ?? [] })),
    power: (d.power ?? []).map((c) => ({ ...c, most: c.most ?? 1 })),
    objectives: (d.objectives ?? []).map((c) => ({ ...c, most: c.most ?? 1 })),
    bonuses: (d.bonuses ?? []).map((c) => ({ ...c, most: c.most ?? 1 })),
  }
}

/** What the bonuses claimed come to, points and multipliers apart. */
export function claimedBonus(bonuses: Claim[], claims: Claims): string {
  const sum = (multiplier: boolean) =>
    bonuses.filter((b) => !!b.multiplier === multiplier).reduce((n, b) => n + b.value * (claims.bonuses[b.name] ?? 0), 0)
  const multipliers = bonuses.some((b) => b.multiplier) ? `, multipliers claimed: ${sum(true)}` : ""
  return `Bonus points claimed: ${sum(false)}${multipliers}`
}

const DAY = 86_400_000
const WEEKDAYS = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"]

/** Each start and end of a contest in one year, in milliseconds. */
function runnings(d: ContestDates, year: number): [number, number][] {
  const { weekday, week, months } = d
  if (!weekday) return [running(d, year)]
  const all: [number, number][] = []
  for (let at = Date.UTC(year, 0, 1); at < Date.UTC(year + 1, 0, 1); at += DAY) {
    const day = new Date(at)
    if (day.getUTCDay() !== WEEKDAYS.indexOf(weekday)) continue
    if (week && Math.ceil(day.getUTCDate() / 7) !== week) continue
    if (months?.length && !months.includes(day.getUTCMonth() + 1)) continue
    all.push(running({ local: d.local, date: day.toISOString().slice(0, 10), start: d.start, hours: d.hours, minutes: d.minutes }, year))
  }
  return all
}

/** The start and end in one year of a contest that is not held each week. */
function running(d: ContestDates, year: number): [number, number] {
  const from = (midnight: number): [number, number] => {
    let start = midnight + (d.days ?? 0) * DAY + Number(d.start.slice(0, 2)) * 3_600_000 + Number(d.start.slice(2)) * 60_000
    if (d.local) {
      const clock = new Date(start)
      start = new Date(clock.getUTCFullYear(), clock.getUTCMonth(), clock.getUTCDate(), clock.getUTCHours(), clock.getUTCMinutes()).getTime()
    }
    return [start, start + (d.hours ?? 0) * 3_600_000 + (d.minutes ?? 0) * 60_000]
  }
  if (d.date) return from(Date.parse(`${d.date}T00:00Z`))
  const month = d.month ?? 1
  if (d.day) return from(Date.UTC(year, month - 1, d.day))
  const first = Date.UTC(year, month - 1, 1)
  const toSaturday = (6 - new Date(first).getUTCDay() + 7) % 7
  const days = new Date(Date.UTC(year, month, 0)).getUTCDate()
  let day = 1 + toSaturday
  if (d.saturday === "last" || d.saturday === "last-full") {
    const latest = d.saturday === "last" ? days : days - 1
    while (day + 7 <= latest) day += 7
  } else day += 7 * (Number(d.saturday) - 1)
  return from(first + (day - 1) * DAY)
}

/**
 * The running of a contest to set up now: the one going on, one that ended
 * in the last ten days and may still need its log, or else the next. A
 * contest held each week or month is over at its end.
 */
export function nextRunning(dates: ContestDates[], now: number): { since: string; until: string } | null {
  const year = new Date(now).getUTCFullYear()
  const all = [year - 1, year, year + 1].flatMap((y) => dates.flatMap((d) => runnings(d, y).map(([from, end]) => [from, end, d.weekday ? end : end + 10 * DAY]))).sort((a, b) => a[0] - b[0])
  const at = all.find(([from, end]) => from <= now && now < end) ?? all.find(([, , kept]) => kept > now)
  const text = (ms: number) => new Date(ms).toISOString().slice(0, 16)
  return at ? { since: text(at[0]), until: text(at[1]) } : null
}

/**
 * The exchange to send with the next contact: what was typed, or else the
 * one set up for the contest. `#` becomes the serial number, in three figures
 * at least, and `@` the UTC time, such as `1749`. A word that ends in `>` is
 * sent once, and after that whatever the last station sent, or as many of its
 * last characters as the figure after the `>` says. Each `?` becomes a letter
 * that changes with the serial number.
 */
export function exchangeToSend(typed: string, setup: ContestSetup | null, nextSerial: number | null | undefined, now = Date.now(), last?: string | null): string {
  if (typed.trim() || !setup?.sentExchange) return typed
  const serial = nextSerial ?? 1
  let places = 0
  return setup.sentExchange
    .replace(/([^\s#]+)>(\d?)/, (_, first: string, end: string) => (last && end ? last.slice(-Number(end)) : last) || first)
    .replace(/\?/g, () => groupLetter(serial, places++))
    .replace("#", String(serial).padStart(3, "0")).replace("@", new Date(now).toISOString().slice(11, 16).replace(":", ""))
}

/** A letter for one place of a group, the same each time for one serial number. */
function groupLetter(serial: number, place: number): string {
  const mixed = Math.imul(serial * 31 + place + 1, 0x9e3779b1)
  return String.fromCharCode(65 + ((mixed ^ (mixed >>> 15)) >>> 0) % 26)
}

/** The next serial number on `band`, from the log's one sequence or the band's own. */
export function serialOn(view: Pick<ContestView, "nextSerial" | "nextSerials"> | null, band: string | null | undefined): number | null {
  if (view?.nextSerials) return band ? view.nextSerials[band.toUpperCase()] ?? 1 : null
  return view?.nextSerial ?? null
}

/** `UTC` day or day and time as the logbook takes it, or null when unreadable. */
function moment(raw: string): string | null {
  const m = /^(\d{4})-?(\d{2})-?(\d{2})(?:[T ](\d{2}):?(\d{2}))?$/.exec(raw)
  if (!m) return null
  return m[4] ? `${m[1]}-${m[2]}-${m[3]}T${m[4]}:${m[5]}` : raw
}

/** Whether the setup's score multiplies the points. */
export function multiplied(setup: ContestSetup): boolean {
  return setup.definition ? setup.definition.multipliers.some((m) => !m.bonus) : setup.multiplier !== "none"
}

const placeNote = (p: PlacePoints) =>
  `own country ${p.sameCountry}, own continent ${p.sameContinent}${p.northAmerica == null ? "" : `, within North America ${p.northAmerica}`}, else ${p.otherContinent}`

const list = (words: string[] | undefined) => (words ?? []).join("/")
const places = (codes: string[]) => (codes.length > 3 ? `${codes.length} countries` : list(codes))

const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]

/** A condition in a few words: `DX`, `2 m`, `own country`. */
function whenNote(c: Condition | undefined): string {
  if (!c) return ""
  const words = [
    c.mine && `from ${places(c.mine)}`,
    c.theirs && `with ${places(c.theirs)}`,
    c.myContinents && `from ${list(c.myContinents)}`,
    c.theirContinents && `with ${list(c.theirContinents)}`,
    c.country && `${c.country} country`,
    c.continent && `${c.continent} continent`,
    c.exchange && `${c.exchange} exchange`,
    c.sameWord && "with the same exchange",
    c.sent && `sending ${list(c.sent)}`,
    c.received && `for ${list(c.received)}`,
    c.bands && `on ${list(c.bands).toLowerCase()}`,
    c.modes && list(c.modes),
    c.onlyModes && list(c.onlyModes),
    c.atSea && "at sea",
    c.satellite && "through a satellite",
    c.calls && `with ${c.calls.length > 3 ? `${c.calls.length} stations` : list(c.calls)}`,
    c.prefixes && `with ${list(c.prefixes)}`,
    c.area && `${c.area} call area`,
    c.portable != null && (c.portable ? "with portable stations" : "with fixed stations"),
    c.myPortable != null && (c.myPortable ? "from portable stations" : "from fixed stations"),
    c.areas && `call area ${c.areas.join(", ")}`,
    c.signs && `with stations signing ${c.signs.map((s) => `/${s}`).join(" or ")}`,
    c.endings && `with calls ending in ${list(c.endings)}`,
    c.nearer && `under ${Math.round(c.nearer / 1000)} km`,
    c.months && `in ${c.months.map((m) => MONTHS[m - 1]).join(" and ")}`,
    c.days && `on ${c.days.map((day) => day[0].toUpperCase() + day.slice(1)).join(" and ")}`,
    c.hours && `from ${c.hours.map((h) => `${h.from} to ${h.until}`).join(" and ")} UTC`,
    c.not && `not ${whenNote(c.not)}`,
    c.any && c.any.map(whenNote).join(" or "),
  ]
  return words.filter(Boolean).join(" ")
}

function ruleNote(r: ScoreRule, others: number): string {
  const d = r.distance
  const distance = d?.table?.length ? "points by a table of distances" : d && `${d.base ? `${d.base} + ` : ""}1 per ${d.perKm === 1 ? "" : `${d.perKm} `}km${d.most ? `, at most ${d.most}` : ""}${(d.times ?? 1) !== 1 ? `, × ${d.times! / (d.over ?? 1)}` : ""}`
  const number = r.perNumber && `${r.perNumber === 1 ? "" : `${r.perNumber} × `}the number received${r.orReport ? ", or the report without one" : ""}${r.besides ? `, and ${r.besides} more` : ""}`
  return [whenNote(r.when) || (others ? "else" : ""), distance ?? number ?? `${r.points ?? 0}${r.degrees ? " + 1 per degree" : ""}${r.clocks ? " + 1 per hour between the clocks" : ""}${r.tens ? " + 1 per ten degrees" : ""}`].filter(Boolean).join(" ")
}

/** `day`, `hour`, `30 minutes`. */
function slotNote(minutes: number | undefined): string {
  if (!minutes || minutes === 1440) return "day"
  if (minutes === 60) return "hour"
  return minutes % 60 ? `${minutes} minutes` : `${minutes / 60} hours`
}

/** `Example QSO party · CW 2, DG 2, else 1 pt · county per band · dupe per band · rover`. */
export function definitionNote(d: ContestDefinition): string {
  const groups = Object.entries(d.points).map(([g, p]) => `${g} ${p}`)
  const p = d.placePoints
  const points = d.zonePoints?.length
    ? `CQ zone table${d.doubleDxBands?.length ? `, double intercontinental on ${d.doubleDxBands.join(", ")}` : ""}`
    : d.scoring?.length
    ? `${d.scoring.map(ruleNote).join(", ")} pts`
    : p
    ? [`${placeNote(p)} pts`, ...(d.bandPoints ?? []).map((b) => `on ${b.bands.map((x) => x.toLowerCase()).join(", ")}: ${placeNote(b.points)} pts`)].join("; ")
    : groups.length ? `${groups.join(", ")}, else ${d.pointsPerQso} pt` : `${d.pointsPerQso} pt`
  const slot = d.againAfterPause ? "period" : slotNote(d.slotMinutes)
  const mults = d.multipliers.length
    ? d.multipliers.map((m) => {
        const word = m.name ?? MULTIPLIER_WORDS[m.kind]
        const name = m.bonus ? `${m.bonus} points for each new ${word}${(m.times ?? 1) > 1 ? ` in the first ${m.times} contacts` : ""}`
          : (m.group ?? 1) > 1 ? `each ${m.group} of ${word}` : word
        return (m.bandsRequired ?? 1) > 1 ? `${name} once after ${m.bandsRequired} bands` : m.per === "contest" ? name : `${name} per ${m.per === "band-mode" ? "band and mode" : m.per === "slot" ? slot : m.per === "band-slot" ? `band and ${slot}` : m.per === "band-mode-slot" ? `band, mode and ${slot}` : m.per}`
      }).filter((note, i, all) => all.indexOf(note) === i).join(" + ")
    : "no multiplier"
  const dupe = (d.dupe === "band-adif" ? "once per band and ADIF mode or submode" : d.dupe === "band-mode" ? "dupe per band and mode" : d.dupe === "band" ? "dupe per band" : d.dupe === "band-digital" ? "once per band on digital and once on the other modes" : d.dupe === "satellite" ? "once per satellite, band and mode, and one FM contact per satellite" : "one contact per station")
    + (d.slotMinutes || d.againAfterPause ? `, again each ${slot}` : "")
    + (d.againMinutes ? `, again after ${d.againMinutes} minutes` : "")
    + (d.againAfterAnother ? ", again after one contact between" : "")
  const scope = { contest: "", band: " per band", mode: " per mode", "band-mode": " per band and mode", slot: ` per ${slot}`, "band-slot": ` per band and ${slot}`, "band-mode-slot": ` per band, mode and ${slot}` }
  const bonus = (d.bonusStations ?? []).map((b) => `${b.points} bonus points for ${b.calls?.join(", ") ?? `each ${list(b.received)}`}${scope[b.per ?? "contest"]}`)
  return [d.name ?? d.id, d.negative ? "every point counts below zero, and the lowest score wins" : null, points, mults, d.multiplyByQsos ? "multiply by valid QSOs" : null, d.bandSums ? "each band scored by itself" : d.sums?.length ? `scored by itself ${d.sums.map(whenNote).join(", ")}${d.bestSums ? `, the best ${d.bestSums} count` : ""}` : null, d.bestDays ? `the best ${d.bestDays} UTC days count` : null, dupe, d.bandsAsOne?.length ? `one contact per station on ${d.bandsAsOne.map((b) => b.toLowerCase()).join(", ")} together` : null, d.secondMode ? `${d.secondMode} pt more in a second mode` : null, d.rover ? "rover" : null, d.qtc ? `QTCs, ${d.qtc.most} at most with one station` : null, d.fixedBonus ? `plus ${d.fixedBonus} points` : null, ...bonus].filter(Boolean).join(" · ")
}

/** The limits that bind an entry in `category` with so many `transmitters`, worded: `10 min on a band before changing · 8 band changes an hour`. */
export function bandLimitNote(d: ContestDefinition, category: string | null | undefined, transmitters?: string | null): string | null {
  const names = (list: string[] | undefined, value: string | null | undefined) =>
    !list?.length || (!!value && list.some((c) => c.trim().toUpperCase() === value.trim().toUpperCase()))
  const binds = (l: BandChangeLimit) => names(l.categories, category) && names(l.transmitters, transmitters)
  const words = (d.bandChanges ?? [])
    .filter(binds)
    .flatMap((l) => [
      l.minutesOnBand ? `${l.minutesOnBand} min on a band before changing` : null,
      l.perHour ? `${l.perHour} band change${l.perHour === 1 ? "" : "s"} an hour` : null,
    ])
    .filter(Boolean)
  return words.length ? words.join(" · ") : null
}

function looksLikeDefinition(d: unknown): d is ContestDefinition {
  const x = d as Partial<ContestDefinition> | null
  return !!x && typeof x.id === "string" && typeof x.pointsPerQso === "number" && Array.isArray(x.multipliers) && typeof x.points === "object"
}

type Store = Pick<Storage, "getItem" | "setItem" | "removeItem">

/** The saved setup, or null when no contest is running or the saved text is unreadable. */
export function readContest(store: Store): ContestSetup | null {
  try {
    const saved = JSON.parse(store.getItem(CONTEST_KEY) ?? "null") as Partial<ContestSetup> | null
    if (!saved || typeof saved.id !== "string" || !saved.id.trim()) return null
    const multiplier = MULTIPLIERS.some(([m]) => m === saved.multiplier) ? saved.multiplier! : "none"
    const points = Number.isInteger(saved.points) && saved.points! >= 0 ? saved.points! : 1
    const offMinutes = Number.isInteger(saved.offMinutes) && saved.offMinutes! > 0 ? saved.offMinutes! : null
    const definition = looksLikeDefinition(saved.definition) ? wholeDefinition(saved.definition) : null
    const category = typeof saved.category === "string" ? saved.category : null
    const c = saved.claims
    const claims: Claims = {
      power: typeof c?.power === "string" ? c.power : null,
      objectives: Array.isArray(c?.objectives) ? c.objectives.filter((o) => typeof o === "string") : [],
      bonuses: Object.fromEntries(Object.entries(c?.bonuses ?? {}).filter(([, n]) => Number.isInteger(n) && n > 0)),
      ...(c?.stretch === true && { stretch: true }),
    }
    const text = (v: unknown) => (typeof v === "string" ? v : null)
    return { id: saved.id, points, multiplier, since: text(saved.since), offMinutes, definition, category, until: text(saved.until), claims, sentExchange: text(saved.sentExchange) ?? "",
      transmitters: text(saved.transmitters), overlay: text(saved.overlay), station: text(saved.station), transmitter: saved.transmitter === 0 || saved.transmitter === 1 ? saved.transmitter : null,
      goal: Number.isInteger(saved.goal) && saved.goal! > 0 ? saved.goal! : null }
  } catch {
    return null
  }
}

/** Save `setup`, or forget the contest with null. */
export function saveContest(store: Store, setup: ContestSetup | null): void {
  if (setup) store.setItem(CONTEST_KEY, JSON.stringify(setup))
  else store.removeItem(CONTEST_KEY)
}

/**
 * The setup the form describes, or the reason it cannot start. The id is
 * the ADIF `CONTEST_ID`, upper case; points are whole and not negative.
 */
export function setupFrom(form: {
  id: string
  points: string
  multiplier: Multiplier
  since: string
  offMinutes?: string
  definition?: ContestDefinition | null
  until?: string
  claims?: Claims
  sentExchange?: string
  goal?: string
}): ContestSetup | string {
  const id = form.id.trim().toUpperCase()
  if (!id) return "Name the contest, such as ARRL-SS-CW"
  if (/\s/.test(id)) return "Use a contest id without spaces, such as ARRL-SS-CW"
  const points = Number(form.points.trim())
  if (!form.points.trim() || !Number.isInteger(points) || points < 0) return `Points per contact must be a whole number, not ${form.points}`
  const [since, until] = [form.since, form.until ?? ""].map((raw) => raw.trim() && moment(raw.trim()))
  if (since === null || until === null) return `${(since === null ? form.since : form.until)!.trim()} is not a date (YYYY-MM-DD, or YYYY-MM-DDTHH:MM)`
  if (since && until && since.replaceAll("-", "") >= until.replaceAll("-", "")) return "The contest must end after it starts"
  const off = (form.offMinutes ?? "").trim()
  const offMinutes = off ? Number(off) : null
  if (offMinutes !== null && !(Number.isInteger(offMinutes) && offMinutes > 0))
    return `The shortest off period must be whole minutes, not ${off}`
  const aim = (form.goal ?? "").trim()
  const goal = aim ? Number(aim) : null
  if (goal !== null && !(Number.isInteger(goal) && goal > 0)) return `The goal must be a whole number of contacts, not ${aim}`
  return {
    goal, id, points, multiplier: form.multiplier, since: since || null, offMinutes, definition: form.definition ?? null,
    until: until || null, claims: form.claims ?? NO_CLAIMS, sentExchange: (form.sentExchange ?? "").trim().toUpperCase().replace(/\s+/g, " "),
  }
}

const signed = (n: number) => (n < 0 ? `−${-n}` : String(n))

/** `TEST-SPRINT · 12 contacts · 24 pts × 8 = 192`, and what does not count. */
export function scoreLine(id: string, v: Omit<ContestView, "rates">, multiplies: boolean): string {
  const contacts = `${v.qsos} contact${v.qsos === 1 ? "" : "s"}`
  const dupes = v.dupes ? ` (+${v.dupes} dupe${v.dupes === 1 ? "" : "s"})` : ""
  const factors = [multiplies ? v.multipliers : null, (v.factor ?? 1) !== 1 ? (v.factor ?? 1) / (v.factorOver ?? 1) : null].filter((f) => f != null)
  // The parts of a total below zero come without a sign.
  const below = v.total < 0
  const bonus = v.bonus ? ` ${below ? "−" : "+"} ${v.bonus}` : ""
  const points = below ? `−${v.points} pts` : v.qtcs ? `(${v.points} + ${v.qtcs} QTCs)` : `${v.points} pts`
  const score = !factors.length && !bonus ? `${signed(v.total)} pts` : `${points}${factors.map((f) => ` × ${f}`).join("")}${bonus} = ${signed(v.total)}`
  const aside = [v.notCounted ? `${v.notCounted} not counted` : null, v.unplaced ? `${v.unplaced} with no points yet` : null].filter(Boolean)
  return [id, `${contacts}${dupes}`, score, ...aside].join(" · ")
}

/**
 * What the goal and the next multiplier ask for: `needs 42 an hour for 500 ·
 * a new multiplier is worth 3.4 contacts`. A new multiplier adds the points
 * so far, and a contact adds its points times the multipliers.
 */
export function planLine(setup: ContestSetup, v: Pick<ContestView, "qsos" | "multipliers" | "qtcs">, now: number): string | null {
  const parts: string[] = []
  if (setup.goal) {
    const left = setup.goal - v.qsos
    const at = (raw: string) => Date.parse(raw.includes("T") ? `${raw}Z` : `${raw.replace(/^(\d{4})-?(\d{2})-?(\d{2})$/, "$1-$2-$3")}T00:00Z`)
    const end = setup.until ? at(setup.until) : NaN
    const start = setup.since ? at(setup.since) : now
    const hours = (end - Math.max(now, start)) / 3_600_000
    if (left <= 0) parts.push(`goal of ${setup.goal} reached`)
    else if (hours > 0) parts.push(`needs ${Math.ceil(left / Math.max(hours, 1 / 60))} an hour for ${setup.goal}`)
    else parts.push(`${left} short of ${setup.goal}`)
  }
  if (multiplied(setup) && v.multipliers > 0 && v.qsos > 0)
    parts.push(`a new multiplier is worth ${((v.qsos + (v.qtcs ?? 0)) / v.multipliers).toFixed(1)} contacts`)
  return parts.length ? parts.join(" · ") : null
}

/** What logging the line would add, before Enter: `+2 pts, new multiplier`. */
export function checkNote(c: ContestCheck, negative = false): string {
  const note = `${negative ? "−" : "+"}${c.points} pt${c.points === 1 ? "" : "s"}${c.newMultiplier ? ", new multiplier" : ""}`
  return [note, c.notCounted, c.bandChange].filter(Boolean).join(" · ")
}

/** `6 in 10 min · 14 in 60 min · on 1h05 · 2 breaks · 3 band changes`. */
export function rateLine(r: ContestRates, onLimit?: number | null): string {
  const most = onLimit ? ` of ${Math.floor(onLimit / 60)}h` : ""
  const on =
    r.onMinutes === null
      ? null
      : `on ${Math.floor(r.onMinutes / 60)}h${String(r.onMinutes % 60).padStart(2, "0")}${most}, ${r.offPeriods} break${r.offPeriods === 1 ? "" : "s"}`
  const bands = `${r.bandChanges} band change${r.bandChanges === 1 ? "" : "s"}`
  return [`${r.last10} in 10 min`, `${r.last60} in 60 min`, on, bands].filter(Boolean).join(" · ")
}

/**
 * The same readouts the logbook gives, for the preview: contacts by start
 * minute, breaks of at least `offMinutes` left out of on time.
 */
export function ratesOf(rows: { date: string; time: string; band: string }[], now: Date, offMinutes: number | null): ContestRates {
  const minute = (r: { date: string; time: string }) => Date.parse(`${r.date}T${r.time.slice(0, 2)}:${r.time.slice(2, 4)}:00Z`) / 60_000
  const order = [...rows].sort((a, b) => minute(a) - minute(b))
  const t = Math.floor(now.getTime() / 60_000)
  const within = (m: number) => order.filter((r) => minute(r) <= t && t - minute(r) < m).length
  const byHour: ContestRates["byHour"] = []
  let on = 0
  let offPeriods = 0
  let bandChanges = 0
  order.forEach((r, i) => {
    const hour = `${r.date} ${r.time.slice(0, 2)}`
    const last = byHour[byHour.length - 1]
    if (last?.hour === hour) last.qsos++
    else byHour.push({ hour, qsos: 1 })
    if (i === 0) return
    const gap = minute(r) - minute(order[i - 1])
    if (offMinutes !== null && gap >= offMinutes) offPeriods++
    else on += gap
    if (r.band && order[i - 1].band && r.band !== order[i - 1].band) bandChanges++
  })
  return {
    last10: within(10),
    last60: within(60),
    byHour,
    onMinutes: offMinutes === null ? null : on,
    offPeriods: offMinutes === null ? 0 : offPeriods,
    bandChanges,
  }
}
