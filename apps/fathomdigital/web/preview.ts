// A made-up station, so the page can be tried in a browser. Nothing here
// listens or sends.

import type { UpdateView } from "@fathom/ui"
import type { Backend, Heard, Macros, Mail, RadioView, Reading, ScopeSeen, Sending, Transfers, WinlinkView } from "./api.ts"
import { isJs8, PERIOD } from "./settings.ts"
import type { Place, Station } from "./stations.ts"

const SIGNALS = [
  { hz: 820, level: 200, width: 31, text: "CQ CQ CQ de N0CALL N0CALL FN31 pse k\r\n" },
  { hz: 1240, level: 130, width: 31, text: "N0CALL de N0CALL test signal, not on the air\r\n" },
  { hz: 2210, level: 170, width: 170, text: "RYRYRY CQ TEST DE N0CALL N0CALL FN31 K\r\n" },
]

const BEACONS: [string, number, number][] = [["K1ABC FN31 37", 1448, -3], ["K1ABD FN31 23", 1498, -27], ["K1ABC/P 0", 1560, -21], ["<K1ABD/P> FN31AB 23", 1583, -24]]
const TEXTS: [string, number, number][] = [["K1ABC: @ALLCALL CQ CQ CQ FN31", 700, -4], ["K1ABD: K1ABC HELLO …", 1200, -14]]
const MINUTE: [string, number, number][] = [["CQ K1ABC FN31", 500, -4], ["K1ABC K1ABD -12", 1000, -20]]
const PERIODS = [
  [["CQ K1ABC FN31", 900, -6], ["K1ABD K1ABC -12", 1650, -18], ["CQ N0CALL", 2300, 2]],
  [["CQ TEST K1ABD FN31", 520, -14], ["K1ABC K1ABD FN31", 905, -21], ["K1ABC K1ABD R-09", 1650, -9]],
] as const

const WARNING = "TEST ONLY. NOT A REAL WARNING.\nLIGHT BUOY 4 UNLIT."

/** Made-up places near the middle of FN31. */
function places(now: number): Extract<Heard, { type: "station" }>[] {
  const place = (lat: number, lon: number, symbol: string, symbol_name: string, comment: string): Place => ({
    heard_ms: now, lat, lon, precision_km: 0.009, blurred: false, course_deg: null, speed_knots: null, altitude_m: null, range_km: null, symbol, symbol_name, comment, track: [],
  })
  const station = (name: string, ago: number, more: Partial<Station>): Extract<Heard, { type: "station" }> => ({
    type: "station", key: more.what === "object" ? `object:${name}` : name,
    station: { name, what: "station", reported_by: null, gateway: null, first_heard_ms: now - 3_600_000, last_heard_ms: now - ago * 60_000, reports: 4, copies: 3, path: ["K1ABC-10*", "WIDE2-1"], place: null, status: null, weather: null, telemetry: null, ...more },
  })
  const nothing = { rain_hour_mm: 0, rain_day_mm: null, rain_since_midnight_mm: 1.5, snow_day_mm: null, sunlight_wm2: null, equipment: "wRSW" }
  return [
    station("K1ABD", 40, { status: "monitoring 144.390", gateway: "K1ABC" }),
    station("K1ABC-10", 12, { place: { ...place(41.92, -73.4, "/#", "Digipeater", "on the hill"), range_km: 40, altitude_m: 420 }, telemetry: { heard_ms: now, sequence: "005", readings: [{ name: "Battery", value: 13.2, unit: "V" }], switches: [{ name: "Door", label: "open", on: false }] } }),
    station("FINISH", 6, { what: "object", reported_by: "K1ABC", place: place(41.35, -72.7, "/A", "Aid station", "first aid at the finish") }),
    station("K1ABD-13", 2, { place: place(41.6, -72.45, "/_", "Weather station", ""), weather: { heard_ms: now, wind_from_deg: 220, wind_ms: 3.1, gust_ms: 6.7, temperature_c: -4.4, humidity_percent: 71, pressure_hpa: 1013.2, ...nothing } }),
    station("N0CALL-9", 0, { place: { ...place(41.5, -73, "/>", "Car", "on the road"), course_deg: 88, speed_knots: 36, track: [[41.42, -73.3], [41.45, -73.2], [41.49, -73.1]] } }),
  ]
}

let [faxOrder, faxChart, faxCount, faxRows] = [0, 0, 0, 0]
/** Hell by rows, a dot high each. */
const LETTERS = [
  "..####...###..........####...#####.........#...#...###....####...###...#......#.............#####..#...#..####.....#...",
  ".#......#...#.........#...#..#.............##..#..#..##..#......#...#..#......#.............#......##..#......#...##...",
  ".#......#.#.#.........#...#..####..........#.#.#..#.#.#..#......#####..#......#.............####...#.#.#....##.....#...",
  ".#......#..#..........#...#..#.............#..##..##..#..#......#...#..#......#.............#......#..##......#....#...",
  ".#####...##.#.........####...#####.........#...#...###....####..#...#..#####..#####.........#......#...#..####....###..",
  ".......................................................................................................................",
  ".......................................................................................................................",
]

/** Columns in a second of each kind, and how many show one column of the letters. */
const HELL_SPEED: Record<string, [number, number]> = { hell: [17.5, 1], "hell-smt": [60, 5], "hell-cmt": [40, 3] }

/** A column of them as base64, with a little noise. */
function hellColumn(n: number, each: number): string {
  const x = Math.floor(n / each) % LETTERS[0]!.length
  return btoa(String.fromCharCode(...Array.from({ length: 28 }, (_, up) => Math.round((LETTERS[6 - (up >> 2)]![x] === "#" ? 175 : 0) + 80 * Math.random()))))
}

/** A row of a made-up weather chart, 905 wide, as base64. */
function chartRow(y: number): string {
  let raw = ""
  for (let x = 0; x < 905; x++) {
    const far = Math.hypot(x - 520, (y - 230) * 1.3)
    const border = x > 45 && y > 10 && (x < 50 || x > 898 || y < 15)
    raw += String.fromCharCode(x > 45 && (border || far % 60 < 3 || Math.abs(x - 2 * y - 100) < 2) ? 0 : 255)
  }
  return btoa(raw)
}

/** Rows of a made-up picture, 240 wide, as base64. */
function colors(first: number, rows: number, picture: number): string {
  let raw = ""
  for (let y = first; y < first + rows; y++)
    for (let x = 0; x < 240; x++) {
      const inside = (x - 120) ** 2 + (y - 96) ** 2 < 2500
      raw += String.fromCharCode(...(inside ? [240, 180, 40] : [x, (y + 60 * picture) % 256, 200 - (x >> 1)]))
    }
  return btoa(raw)
}

export function preview(): Backend {
  const noted: string[] = []
  let version: UpdateView = { on: false, test: false, current: "0.1.0", newer: null, older: [], checked_ms: null, problem: null }
  let hear: (heard: Heard) => void = () => {}
  let show: (view: Transfers) => void = () => {}
  let tell: (news: Sending) => void = () => {}
  let sending: ReturnType<typeof setTimeout> | undefined
  const macros: Macros = { station: { mycall: "N0CALL", mygrid: "FN31" }, texts: { CQ: "CQ CQ CQ de {mycall} {mycall} {mygrid} pse k", Answer: "{call} de {mycall} {mycall} k" } }
  let showMail: (view: Mail) => void = () => {}
  const mail: Mail = {
    call: null,
    problem: null,
    inbox: [{ number: 1, from: "N0CALL-7", to: "N0CALL", text: "net at seven", id: "42", first_heard_ms: Date.now(), last_heard_ms: Date.now(), acknowledged: 0 }],
    outbox: [{ number: 1, to: "N0CALL-7", from: "N0CALL", text: "hello from the hill", transmissions: 1, state: "acknowledged", at_ms: Date.now() }],
  }
  let showWinlink: (view: WinlinkView) => void = () => {}
  const winlink: WinlinkView = {
    internet: false, doing: null, ended: null, problem: null,
    messages: [{ number: 1, date_ms: Date.now() - 3_600_000, from: "K1ABC", to: ["N0CALL"], cc: [], subject: "Exercise on Saturday", packed: null, files: [{ name: "plan.txt", size: 1840 }], state: "received", at_ms: Date.now(), unread: true }],
  }
  const write = (to: string[], subject: string, cc: string[] = [], files: string[] = []) => void winlink.messages.push({ number: Math.max(0, ...winlink.messages.map((m) => m.number)) + 1, date_ms: Date.now(), from: "N0CALL", to, cc, subject, packed: 210, files: files.map((path) => ({ name: path.split("/").at(-1)!, size: 900 })), state: "waiting" })
  let timer: ReturnType<typeof setInterval> | undefined
  let reading: Reading = { kind: "find_psk" }
  let at = 0
  let onSecond = false
  let [power, gain] = [35, 60]
  let radio: RadioView = { connected: true, hz: 14_020_000, mode: "CW", stale: false, why: null, wanted: null, picked: null, contest: null, second: { vfo: "VFOB", hz: 144_390_000, mode: "FM", problem: null }, events: [
    { at_ms: Date.now() - 20_000, kind: "activity_failed", peer: "fathom_logger", name: "2 contacts were refused" },
    { at_ms: Date.now() - 65_000, kind: "app_joined", peer: "fathom_logger", name: "" },
  ], markers: [
    { call: "N0CALL", freq_hz: 14_020_900, mode: "CW", heard_ms: Date.now() - 90_000, sources: ["suite", "pota"], standing: "new", note: "new park, US-9998" },
    { call: "N0CALL", freq_hz: 14_021_500, mode: "CW", heard_ms: Date.now() - 300_000, sources: ["rbn"], standing: "needed", note: "new grid on 20M" },
    { call: "N0CALL", freq_hz: 14_022_050, mode: "CW", heard_ms: Date.now() - 600_000, sources: ["cluster"], standing: "dupe" },
  ] }
  let showRadio: (view: RadioView) => void = () => {}
  let showBand: (seen: ScopeSeen) => void = () => {}
  let band: ReturnType<typeof setInterval> | undefined
  let sharing: (why: string | null) => void = () => {}
  let taping: { path: string; from: number } | null = null
  const began = Date.now()
  const base = { broadcast: false, changed_ms: Date.now(), snr_db: 11, retries: 0, signature: null, held: false, saved_to: null }
  const view: Transfers = {
    call: null,
    problem: null,
    entries: [
      { ...base, number: 1, direction: "receive", peer: "K1ABC", name: "net-notes.txt", size: 1830, done: 1830, state: "verified", held: true },
      { ...base, number: 2, direction: "send", peer: "K1ABC", name: "park.adi", size: 12400, done: 5200, state: "stopped", why: "the link was lost", can_resume: true, retries: 3 },
    ],
  }
  const read = () => {
    for (const n of SIGNALS.keys()) hear({ type: "lost", id: n + 1 })
    const chosen = SIGNALS.map((s, n) => ({ ...s, id: n + 1, rtty: s.width > 100 })).filter((s) => {
      if (reading.kind === "find_psk") return !s.rtty
      if (reading.kind === "find_rtty") return s.rtty
      return reading.kind === "one" && Math.abs(s.hz - (reading.center_hz ?? 0)) < 60
    })
    if (reading.kind === "broadcast") hear({ type: "signal", id: 0, mode: reading.mode, center_hz: reading.center_hz ?? 1700, width_hz: 270, snr_db: null, reversed: false })
    if (reading.kind === "letters") hear({ type: "signal", id: 0, mode: reading.mode, center_hz: reading.center_hz, width_hz: 245, snr_db: null, reversed: false })
    for (const s of chosen)
      hear({ type: "signal", id: s.id, mode: s.rtty ? "rtty-45" : "psk31", center_hz: s.hz, width_hz: 2 * s.width, snr_db: reading.kind === "one" ? null : s.level / 12, reversed: false })
    return chosen
  }
  return {
    preview: true,
    bandStreams: async () => [{ name: "Preview receiver", from: "FathomSDR", rate_hz: 192_000 }],
    scope: async (name) => {
      clearInterval(band)
      if (!name) return
      band = setInterval(() => {
        // Signals at the usual places of 20 m, over noise.
        const levels = Array.from({ length: 4096 }, () => 40 + 12 * Math.random())
        for (const [khz, wide, level] of [[14_014, 1, 130], [14_022.5, 1, 110], [14_071, 8, 105], [14_074.6, 50, 125], [14_080.4, 40, 115], [14_086, 9, 120], [14_120, 55, 118]] as const) {
          const from = Math.round(((khz - 14_060 + 96) / 192) * 4096)
          for (let n = 0; n < wide; n++) levels[from + n] = level - 25 * Math.random()
        }
        showBand({ type: "line", center_hz: 14_060_000, width_hz: 192_000, levels: btoa(String.fromCharCode(...levels.map(Math.round))), overloaded: false, gap: false })
      }, 100)
    },
    onScope: async (show) => {
      showBand = show
      return () => {}
    },
    soundDevices: async () => ({ inputs: [{ label: "Preview input", default: true }], outputs: [{ label: "Preview output", default: true }], streams: [{ name: "Preview stream", from: "FathomSDR", rate_hz: 12000 }] }),
    async send(order) {
      const period = PERIOD[order.mode]
      if (period) {
        const next = Math.ceil((Date.now() - 1500) / period.ms)
        const starts_ms = (next + (order.turn === "next" ? 0 : (next + (order.turn === "odd" ? 1 : 0)) % 2)) * period.ms + 500
        tell({ type: "waiting", text: order.text, starts_ms })
        await new Promise((go) => {
          sending = setTimeout(go, starts_ms - Date.now())
        })
      }
      const seconds = order.microphone ? order.max_tx_s : 4
      tell({ type: "started", text: order.text, seconds, through: "nothing, this is a preview" })
      sending = setTimeout(() => tell({ type: "ended", outcome: "sent", why: null, keyed: true }), seconds * 1000)
    },
    async takeRequests() {},
    onAsked: async () => () => {},
    onTaking: async () => () => {},
    rehearse: async (_mode, rgb) => rgb,
    parcelSeconds: async ({ robustness, points, spare }, bytes) => 14 + bytes / ({ a: 1.4, b: 1, e: 0.7 }[robustness] * { 4: 168, 16: 245, 64: 385 }[points] * (1 - spare / 8)),
    async endSpeech() {
      clearTimeout(sending)
      tell({ type: "ended", outcome: "sent", why: null, keyed: true })
    },
    async stopSending() {
      clearTimeout(sending)
      tell({ type: "ended", outcome: "stopped", why: null, keyed: true })
    },
    async macros(change) {
      if (change?.op === "save") macros.texts[change.name] = change.text
      if (change?.op === "remove") delete macros.texts[change.name]
      if (change?.op === "station") macros.station[change.field] = change.value
      return structuredClone(macros)
    },
    async fillMacro(name, given) {
      return macros.texts[name]!.replace(/\{(\w+)\}/g, (_, field: string) => {
        const value = given[field] || macros.station[field]
        if (!value) throw `{${field}} has no value`
        return value
      })
    },
    async saveText() {},
    log: async () => ({ file: "The preview has no file", problem: null, lines: noted }),
    logNote: async (text) => { noted.push(`${new Date().toISOString().slice(0, 19)}Z WARN  window: ${text}`) },
    showDataFolder: async () => { throw new Error("The preview has no folder") },
    windowPicture: () => Promise.reject(new Error("not in the preview")),
    async savePicture() {},
    async draft() {},
    async showFile() { throw new Error("The preview saves nothing") },
    keepPicture: async (folder, name) => `${folder}/${name}`,
    recordings: async () => [
      { id: "1", bytes: 13_230_044, file: "/home/op/Recordings/RS-44.wav", kind: "audio", from: "FathomSatellite", start_ms: Date.parse("2026-11-28T10:05:00Z"), seconds: 754, freq_hz: 435_640_000, mode: "USB", note: "RS-44" },
      { id: "2", bytes: 3_600_000, file: "/media/disk/20m.sigmf-data", kind: "iq", from: "FathomSDR", start_ms: Date.parse("2026-11-27T14:00:00Z"), seconds: 3600, freq_hz: 14_050_000 },
    ],
    async forgetRecording() {},
    async stationPicked() {},
    async record(path) {
      if (!path) {
        hear({ type: "recorded", path: taping?.path ?? "", why: null })
        taping = null
      } else taping = { path, from: Date.now() }
    },
    async inputGain() {},
    async waterfallDetail() {},
    async listen(from, as) {
      clearInterval(timer)
      const start = Date.now()
      reading = as
      hear({ type: "started", source: from.kind === "file" ? "recording.wav" : "made-up signals", rate_hz: 12000 })
      let last: Reading | null = null
      let chosen: ReturnType<typeof read> = []
      let period = 0
      let id = 100
      timer = setInterval(() => {
        if (last !== reading) {
          // Another place to look closer at does not start over.
          const same = last?.kind === "periods" && reading.kind === "periods" && last.mode === reading.mode
          ;[last, chosen, period] = [reading, read(), same ? period : 0]
        }
        if (reading.kind === "periods") {
          const length = PERIOD[reading.mode]!.ms
          const before = Math.floor((Date.now() + reading.clock_ms) / length) - 1
          if (period !== before) {
            period = before
            const messages = (reading.mode === "wspr" ? BEACONS : reading.mode.startsWith("jt") ? MINUTE : isJs8(reading.mode) ? TEXTS : PERIODS[before % 2]!).map(([text, freq_hz, snr_db], n) => ({ id: id + n, text, freq_hz, snr_db, dt_s: 0.9 + 0.1 * n + (reading.kind === "periods" ? reading.clock_ms : 0) / 1000, quality: 0.9 - 0.25 * n, early: reading.kind === "periods" && reading.mode === "ft8" && n === 0, subtracted: n === 1, guessed: n === 2, focused: false, assumed: false, combined: false, ...(reading.kind === "periods" && reading.mode === "wspr" && { drift_hz: 1 - n }) }))
            id += messages.length
            const all = { type: "period", mode: reading.mode, start_ms: before * length, width_hz: PERIOD[reading.mode]!.widthHz, messages, left_out: false, early: false } as const
            if (reading.mode === "ft8") {
              hear({ ...all, messages: messages.slice(0, 1), early: true })
              setTimeout(() => hear(all), 1500)
            } else hear(all)
          }
        }
        at += 1
        if (taping && at % 6 === 0) hear({ type: "recording", path: taping.path, seconds: (Date.now() - taping.from) / 1000, room_s: 1200 })
        if (from.kind === "file") {
          const seconds = Math.min(8, (Date.now() - start) / 1000)
          if (at % 6 === 0) hear({ type: "playing", seconds, of: 8 })
          if (seconds === 8) return hear({ type: "played" })
        }
        const levels = Array.from({ length: 1366 }, (_, bin) => {
          const hz = bin * 2.93
          const near = (reading.kind === "periods" ? PERIODS[Math.floor(Date.now() / PERIOD[reading.mode]!.ms) % 2]!.map(([, hz, snr]) => ({ hz: hz + 25, level: 130 + 4 * snr, width: 25 })) : SIGNALS).reduce((top, s) => Math.max(top, s.level * Math.exp(-(((hz - s.hz) / s.width) ** 2))), 0)
          return Math.min(255, Math.round(near + 20 + 25 * Math.random()))
        })
        hear({ type: "line", levels, hz_per_bin: 2.93, db_min: -70, db_max: -10 })
        if (at % 3 === 0) hear({ type: "level", peak_db: -14 + Math.random(), clipped: false })
        if (reading.kind === "broadcast" && reading.mode === "sitor-b" && at % 2) hear({ type: "text", id: 0, text: (WARNING + "\n")[(at >> 1) % (WARNING.length + 1)]!, at_ms: Date.now() })
        if (reading.kind === "broadcast" && reading.mode === "navtex" && at % 60 === 0) {
          const [message, over] = [Math.ceil(at / 120), at % 120 === 0]
          const about = "XA07 | station X | subject A (navigational warning) | number 07"
          const [state, repeat] = over ? ["complete" as const, message % 3 === 0] : ["receiving" as const, false]
          hear({ type: "navtex", message, title: `${about} | ${state}${repeat ? " | repeat" : ""}`, text: over ? WARNING : WARNING.split("\n")[0]!, state, repeat, started_ms: began + message * 10_000 })
        }
        if (reading.kind === "time" && at % 12 === 0) {
          const second = Math.floor(Date.now() / 1000)
          const known = at > 72
          const strong = { 2.5: 0, 5: 14, 10: 22, 15: 17, 20: 9, 25: 0 }[(reading.dial_hz ?? 10e6) / 1e6] ?? 0
          if (strong && at > 24) hear({ type: "time_second", station: "WWV", tick_db: strong, other_db: strong > 20 ? 9 : null, second: at > 48 ? second % 60 : null, utc_ms: known ? 1000 * second : null, held: false, ahead_ms: known ? 84 : null, ut1_tenths: known ? 1 : null, summer: known ? false : null, leap: known ? false : null })
        }
        if (reading.kind === "letters") {
          const [columnsS, each] = HELL_SPEED[reading.mode]!
          for (let n = Math.floor(at * 0.083 * columnsS); n < Math.floor((at + 1) * 0.083 * columnsS); n++) hear({ type: "columns", shades: hellColumn(n, each), at_ms: Date.now() })
        }
        if (reading.kind === "voice") {
          const step = at % 120
          const started_ms = began + 83 * (at - step)
          if (step === 0) hear({ type: "voice_over", seconds: 5.6, started_ms: started_ms - 9_960, finished: at % 360 !== 0 })
          else if (step < 72 && step % 3 === 0) hear({ type: "voice", snr_db: 9 + 2 * Math.random(), off_hz: 6, seconds: step / 12, started_ms })
          if (step === 1 && reading.speaker) hear({ type: "speaker", name: reading.speaker, why: null })
        }
        if (reading.kind === "fax") {
          if (reading.order !== faxOrder) {
            faxOrder = reading.order
            if (faxChart) hear({ type: "chart_done", chart: faxChart, rows: faxRows, end: "asked" })
            faxChart = reading.start ? ++faxCount : 0
            if (faxChart) hear({ type: "chart", chart: faxChart, ioc: reading.start!.ioc, lpm: reading.start!.lpm, width: 905, phased: false, clock_ppm: 0, off_hz: 0, started_ms: Date.now() })
            faxRows = 0
          } else if (!faxChart && at % 20 === 0) {
            hear({ type: "chart_waiting" })
            faxChart = ++faxCount
            faxRows = 0
            hear({ type: "chart", chart: faxChart, ioc: 288, lpm: 120, width: 905, phased: true, clock_ppm: 3, off_hz: -20, started_ms: Date.now() })
          }
          if (faxChart) {
            for (let n = 0; n < 5; n++) hear({ type: "chart_rows", chart: faxChart, first: faxRows, gray: chartRow(faxRows++) })
            if (faxRows === 500) {
              hear({ type: "chart_done", chart: faxChart, rows: 498, end: "stop" })
              faxChart = 0
            }
          }
        }
        if (reading.kind === "pictures") {
          // 192 rows of colors, a few at a time.
          const row = (at - 1) % 128
          const picture = Math.ceil(at / 128)
          if (row === 0) hear({ type: "picture", picture, name: "Made up", width: 240, height: 192, header: true, off_hz: 40, started_ms: Date.now() })
          if (row < 96) hear({ type: "picture_rows", picture, first: 2 * row, rgb: colors(2 * row, 2, picture) })
          if (row === 96) hear({ type: "picture_done", picture, rows: 192, clock_ppm: 12, off_hz: 40, rgb: colors(0, 192, picture) })
        }
        if (reading.kind === "hamdrm") {
          const part = Math.floor(((at - 1) % 240) / 4)
          if (at % 12 === 1 && part < 50) hear({ type: "digital_signal", call: at < 24 ? "" : "N0CALL", robustness: "B", wide: false, points: 16, snr_db: 21 + 4 * Math.random(), off_hz: 12, good: true, audio: false })
          if (at % 240 === 200) hear({ type: "digital_lost" })
          if (at % 4 === 1 && part > 9 && part <= 50) {
            const canvas = document.createElement("canvas")
            ;[canvas.width, canvas.height] = [320, 240]
            const paint = canvas.getContext("2d")!
            for (let row = 0; row < 15; row++) {
              paint.fillStyle = `hsl(${200 + 6 * row} 60% ${70 - 3 * row}%)`
              paint.fillRect(0, 16 * row, 320, 16)
            }
            hear({ type: "digital_file", file: 7, name: "cq.jpg", parts: part - 10, of: 40, whole: part === 50, over: part === 50, at_ms: Date.now(), image: part === 50 ? canvas.toDataURL("image/jpeg").split(",")[1]! : null, text: null, why: null })
          }
        }
        if (reading.kind === "packet" && at >= 24 && at % 12 === 0 && at <= 120) {
          // It grows from the top, with a hole.
          const canvas = document.createElement("canvas")
          ;[canvas.width, canvas.height] = [320, 240]
          const paint = canvas.getContext("2d")!
          for (let row = 0; row < at / 8; row++) {
            paint.fillStyle = row === 5 ? "#887766" : `hsl(${200 + 6 * row} 60% ${70 - 3 * row}%)`
            paint.fillRect(0, 16 * row, 320, 16)
          }
          hear({ type: "ssdv", number: 1, started_ms: began, call: "N0CALL", picture: 3, width: 320, height: 240, packets: at / 12 - 2 + (at < 60 ? 1 : 0), missing: at < 60 ? 0 : 1, ended: at === 120, jpeg: canvas.toDataURL("image/jpeg").split(",")[1]! })
        }
        if (reading.kind === "packet" && at === 12) for (const news of places(Date.now())) hear(news)
        if (reading.kind === "pages" && at % 40 === 0) hear({ type: "page", mode: "pocsag", title: "1234567 | function 3 | 1200 baud", text: "TEST ONLY. N0CALL calling K1ABC", at_ms: Date.now() })
        if (reading.kind === "telemetry" && at % 40 === 0) hear({ type: "page", mode: "funcube", title: "FUNcube-1 | message 1 | sequence 1000", text: "TEST ONLY. NOT FROM A SATELLITE.", at_ms: Date.now() })
        if (reading.kind === "frames" && at % 40 === 0) hear({ type: "page", mode: "ax100", title: "AX.100 | 4800 baud | 16 bytes | 0 repaired", text: "000  54 45 53 54 20 4f 4e 4c  TEST ONL\n008  59 2e 20 4e 30 43 41 4c  Y. N0CAL", at_ms: Date.now() })
        if (reading.kind === "hades" && at % 40 === 0) hear({ type: "page", mode: "hades", title: "HADES-L | message | clock 00:01:00 | 800 baud", text: "Message 1\nTEST ONLY. NOT FROM A SATELLITE.", at_ms: Date.now() })
        if (reading.kind === "calls" && at % 40 === 0) hear({ type: "page", mode: "ale-2g", title: "TO K1ABC | THIS WAS N0CALL", text: "TEST ONLY. NOT A REAL CALL.", at_ms: Date.now() })
        if (reading.kind.startsWith("find") && at % 150 === 20) {
          hear({ type: "announced", name: "Olivia 8/250", mode: "olivia-8-250", center_hz: 1499.6, reversed: false, at_ms: Date.now() })
          hear({ type: "announced", name: "PAX", mode: null, center_hz: 2210, reversed: false, at_ms: Date.now() + 1 })
        }
        for (const s of chosen) hear({ type: "text", id: s.id, text: s.text[at % s.text.length]!, at_ms: Date.now() })
      }, 83)
    },
    async readAs(as) {
      reading = as
    },
    keepListening: async () => {},
    onHidden: async () => () => {},
    async stopListening() {
      clearInterval(timer)
      hear({ type: "ended", why: null })
    },
    async periodText(mode, heard, contest) {
      if (isJs8(mode)) {
        const to = heard?.text.split(":")[0] ?? ""
        return { to, text: `N0CALL FN31: ${heard ? `${to} SNR ${heard.snrDb < 0 ? "-" : "+"}${String(Math.abs(Math.round(heard.snrDb))).padStart(2, "0")}` : "CQ CQ CQ"}` }
      }
      if (!heard) return { to: "", text: `CQ ${contest ? `${{ grid: "TEST", field_day: "FD", roundup: "RU", eu_vhf: "TEST" }[contest]} ` : ""}N0CALL` }
      const to = heard.text.replace("CQ TEST", "CQ").split(" ")[1]!
      return { to, text: `${to} N0CALL` }
    },
    async readForm(text) {
      const got = /MESSAGE:\n([^]*?)\nEND MESSAGE/.exec(text)
      if (!got) throw "the form stops before END MESSAGE"
      const to = /^TO: (.*)$/m.exec(text)?.[1] ?? ""
      return { fields: [["TO", to]], message: got[1]!, words: got[1]!.split(/\s+/).length, expected: null }
    },
    async formText(fields) {
      return `ICS 213 GENERAL MESSAGE\nTO: ${fields.to}\nMESSAGE:\n${fields.message}\nEND MESSAGE\n`
    },
    async mail(ask) {
      if (ask.op === "tnc") mail.call = ask.addr ? ask.call : null
      if (ask.op === "queue") mail.outbox.push({ number: mail.outbox.length + 1, to: ask.to, from: null, text: ask.text, transmissions: 0, state: "queued" })
      if (ask.op === "remove_sent") mail.outbox = mail.outbox.filter((m) => m.number !== ask.number)
      if (ask.op === "remove_received") mail.inbox = mail.inbox.filter((m) => m.number !== ask.number)
      if (ask.op === "send" || ask.op === "acknowledge") throw "The preview has no TNC"
      showMail(structuredClone(mail))
    },
    async winlink(ask) {
      if (ask.op === "internet") winlink.internet = ask.on
      if (ask.op === "write") write(ask.to, ask.subject, ask.cc, ask.files)
      if (ask.op === "position") write(["QTH"], "POSITION REPORT")
      if (ask.op === "seen") winlink.messages = winlink.messages.map((m) => (m.number === ask.number ? { ...m, unread: false } : m))
      if (ask.op === "remove") winlink.messages = winlink.messages.filter((m) => m.number !== ask.number)
      if (ask.op === "connect" || ask.op === "wait") throw "The preview connects to nothing"
      showWinlink(structuredClone(winlink))
    },
    winlinkRead: async () => "Check your batteries before Saturday.\n",
    async transfers(ask) {
      if (ask.op === "modem") view.call = ask.addr ? "N0CALL" : null
      else if (ask.op === "remove") view.entries = view.entries.filter((e) => e.number !== ask.number)
      else throw "The preview has no modem"
      show({ ...view })
    },
    pickFile: async () => "/preview/log.adi",
    pickFolder: async () => "/preview/pictures",
    pickSave: async (name) => `/preview/${name}`,
    onHeard: async (to) => {
      hear = to
      return () => {}
    },
    share: async (on) => {
      if (on) sharing(null)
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
    onSharing: async (to) => {
      sharing = to
      return () => {}
    },
    followRadio: async (on) => {
      if (on) setTimeout(() => showRadio(radio))
    },
    radioPower: async (percent) => {
      power = percent ?? power
      return { percent: power, keyed_by: "the RTS line" }
    },
    cardGain: async (device, percent) => {
      if (device === null) throw "this input has no gain of its own to set"
      gain = percent ?? gain
      return { control: "Capture", percent: gain, db: gain / 2 - 20 }
    },
    lookUp: async (call) => {
      if (call !== "K1ABC") throw `nothing is known about ${call}`
      return { call, name: "Alex Example", place: "Example Town, CT", grid: "FN31", source: "your log" }
    },
    stationIdentity: async () => ({ call: "N0CALL", grid: "FN31" }),
    radios: async () => ({ chosen: null, radios: [], problem: null }),
    chooseRadio: async () => {},
    useSecondDial: async (on) => {
      onSecond = on
    },
    tune: async (hz, mode) => {
      const place = (now: { mode: string }) => ({ hz, mode: mode ?? now.mode })
      radio = onSecond ? { ...radio, second: { ...radio.second!, ...place(radio.second!) } } : { ...radio, ...place(radio) }
      showRadio(radio)
    },
    onRadio: async (to) => {
      showRadio = to
      return () => {}
    },
    onSending: async (to) => {
      tell = to
      return () => {}
    },
    onMail: async (to) => {
      showMail = to
      return () => {}
    },
    onWinlink: async (to) => {
      showWinlink = to
      return () => {}
    },
    onTransfers: async (to) => {
      show = to
      return () => {}
    },
  }
}
